//! What a house may build: `HouseClass::CanBuild @ 0x004F7870`,
//! `ObjectTypeClass::FindFactory @ 0x005F7900` (vtable `+0x94` of every
//! TechnoType class) and `HouseClass::CheckBuildLimit @ 0x0050B370`.
//!
//! The computer's unit choosers (`sim::ai_unit_choice`) ask CanBuild with
//! neither flag; FindFactory asks it with both, which skips to the build
//! limit. The chooser dispatch (`sim::ai_base_building`) and the AI trigger
//! factory check (`vera20k-sim-teams`) ask FindFactory. The player's
//! sidebar, its PRODUCE event and the per-frame production check ask all
//! three (`production_tech`).
//!
//! Evidence: instruction reading of all three bodies;
//! `tools/can_build_oracle.py` runs the original CanBuild and
//! CheckBuildLimit (replayed by `can_build_tests`), and
//! `tools/ai_team_oracle.py` runs the choosers with CanBuild's answers
//! hooked.
//!
//! RESIDUALS:
//! - Not a difference: `RequiredHouses=` also admits the countries in the
//!   house's masks (`+0x2C4..+0x2D0`, `0x004F7A07..0x004F7A51`), but only the
//!   House constructor writes them (zero; operand census of each offset,
//!   2026-10-12), so it admits the house's own country only, as VERA does.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType, TechnoTypeCategory};
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};
use crate::rules::rule_policy::DoubleOwnedPolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::ext_module_forbids;
use crate::sim::ext_modules::module_refuses_production;
use crate::sim::ext_modules::{ext_module_ignores_prerequisites, module_grants_production};
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::house_tracking::HouseTracking;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::ProductionState;
use crate::sim::production::build_limit_group_reached;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::FrameChannel;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::determine_house_edge;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{SimSoundEvent, Simulation};

#[cfg(all(test, tests_sim_production))]
#[path = "thief_capture_tests.rs"]
mod thief_capture_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "build_limit_group_tests.rs"]
mod build_limit_group_tests;

/// `HouseClass::CanBuild`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanBuild {
    /// 0.
    No,
    /// 1.
    Yes,
    /// -1: the house is at the type's build limit.
    AtLimit,
}

/// Brutal VERA leaves civilians out of its production roster, including
/// when scenario rules or a Secret Lab unlock one for ordinary production.
pub(super) fn brutal_vera_bans_civilian(
    houses: &Houses,
    policy: crate::rules::rule_policy::RulePolicy,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    obj.category != ObjectCategory::Building
        && (obj.civilian || obj.techno_category == TechnoTypeCategory::Civilian)
        && houses.get(&owner).is_some_and(|house| {
            !house.is_human()
                && !house.bot_uses_player_economy(policy)
                && house.ai_profile() != crate::rules::vera_ai::AiProfile::Original
                && house.difficulty() == HouseDifficulty::Hard
        })
}

/// `HouseClass::CanBuild @ 0x004F7870` for house `owner` and type `obj`.
///
/// A type VERA's room bans ([`crate::sim::game_options::RoomBans`]) or a
/// Wasm module's `ProductionAllowed` answer disallows, or a module's
/// `AllowType` forbids, is refused first, whatever the flags. With
/// `skip_tech` (the first flag),
/// only the build limit is asked ([`build_limit`]). Otherwise, in order (`0x004F7889..0x004F7BE5`):
/// - `TechnoType+0xC98` refuses; only the constructor writes it, with 0
///   (`0x007113CC`);
/// - a `PrerequisiteOverride=` BuildingType the house has on the map
///   (`+0x5550`) skips to the build limit;
/// - a matching owned Secret Lab grant skips to the build limit;
/// - `TechLevel=-1` refuses;
/// - `RequiresStolenThirdTech=`, `RequiresStolenSovietTech=` or
///   `RequiresStolenAlliedTech=` (`+0xD9B`, `+0xD9C`, `+0xD9D`) refuses
///   unless the house stole that tech;
/// - `RequiredHouses=` (`+0xDA0`) without the house's bit refuses;
/// - `ForbiddenHouses=` (`+0xDA4`) with it refuses;
/// - with super weapons off (`0xA8B263`), a BuildingType whose
///   `SuperWeapon=` is `DisableableFromShell=` refuses unless `[General]
///   BuildTech=` lists it;
/// - a TechLevel above the house's (`+0x1D4`, signed) refuses;
/// - a house no human controls is answered Yes: neither its prerequisites
///   nor its build limit are asked;
/// - a human house needs every `Prerequisite=` entry on the map
///   ([`prerequisite_on_map`], `0x004F7BF1..0x004F7F52`), then the build
///   limit.
///
/// Nothing here reads `Owner=`: [`find_factory`] matches it against the
/// factory building's, so a captured factory of another side builds that
/// side's types.
///
/// When Ares plays, installed CanBuild10021B00 replaces that stock outer route:
/// ordinary qualification includes FactoryOwners100221A0, and a prerequisite
/// override or lab grant still needs the shared factory search10020D40. Offline
/// factories answer AtLimit; online candidates continue to the common limit
/// owner, whose Ares signed-capacity branch has executed component controls in
/// `tools/rules_oracle/ares_factory_owners.json`. This does not claim the whole
/// Ares qualification prefix, every additional prerequisite policy or hijacking.
pub fn can_build(
    entities: &EntityStore,
    interner: &StringInterner,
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
    skip_tech: bool,
    count_in_production: bool,
) -> CanBuild {
    if brutal_vera_bans_civilian(houses, session.rule_policy(), owner, obj) {
        return CanBuild::No;
    }
    let trainer = debug_flags_for(session, debug_tools, houses, owner);
    if trainer.tech_all {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    // VERA's room bans (`RoomBans`, no gamemd option) refuse a banned type
    // to every house, ahead of the build-limit-only FindFactory route the
    // computer's teams take.
    if session.game_options().bans.bans_type(obj) {
        return CanBuild::No;
    }
    // VERA extension, Wasm module `ProductionAllowed` (RFC 0001 appendix
    // 4.5, `sim::ext_modules::decide`): a type a module disallowed to this
    // house at the latest once-per-frame step is refused here, at
    // CanBuild's entry, whatever the flags, as a room ban is. Without a
    // refusal kept this is one branch.
    // A Wasm module's `AllowType` forbid (RFC 0001 appendix 5.3, VERA-only)
    // refuses the type to this house the same way, on every route.
    if module_refuses_production(houses, triggers, rules, owner, obj)
        || ext_module_forbids(houses, ext_modules, rules, owner, obj)
    {
        return CanBuild::No;
    }
    // VERA extension, RFC 0001 0.3.0: a module's `IgnorePrerequisites` on
    // this house, or a `ProductionAllowed` answer of 2 for this type, skips
    // the technology, country and prerequisite gates below as the trainer's
    // Tech All does, after the bans and refusals above, keeping the limits.
    if skip_tech
        || ext_module_ignores_prerequisites(houses, ext_modules, owner)
        || module_grants_production(houses, triggers, rules, owner, obj)
    {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    let Some(house) = houses.get(&owner) else {
        return CanBuild::No;
    };
    let player_rules = house.uses_player_rules(session.rule_policy());
    let ares = rules.ares_form();
    let status = requirements_met(
        entities,
        interner,
        type_tech_levels,
        session,
        debug_tools,
        houses,
        rules,
        owner,
        house,
        obj,
    );
    let bypass_prerequisites = status == RequirementStatus::Overridden;
    if !ares && bypass_prerequisites {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    // Ares qualification4 skips ordinary requirements/prerequisites, but its
    // outer CanBuild10021BA1 still asks the real factory and build-limit owners.
    // Ares PrereqValidate10021B00 refuses every answer below Complete, its
    // Unbuildable included.
    if status < RequirementStatus::Complete {
        return CanBuild::No;
    }
    if !rules.ares_form() && !player_rules {
        if rules.phobos()
            && build_limit_group_reached(entities, interner, production, houses, rules, owner, obj)
        {
            return CanBuild::AtLimit;
        }
        return CanBuild::Yes;
    }
    if !bypass_prerequisites
        && player_rules
        && !owns_prerequisites(entities, interner, rules, house, obj)
    {
        return CanBuild::No;
    }
    if ares {
        match query_factory(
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
            true,
            true,
            false,
            true,
        ) {
            FactorySearch::Missing | FactorySearch::BuildLimitRefused => return CanBuild::No,
            FactorySearch::Offline => return CanBuild::AtLimit,
            FactorySearch::Online(_) | FactorySearch::Primary(_) => {}
        }
    }
    build_limit(
        entities,
        interner,
        production,
        session,
        houses,
        rules,
        owner,
        obj,
        count_in_production,
    )
}

/// The eligible online producer for a new player order. A type at its
/// build limit can remain on the sidebar, but cannot start another item.
pub(crate) fn player_factory_for_new_order(
    entities: &EntityStore,
    interner: &StringInterner,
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
) -> Option<u64> {
    if can_build(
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
    ) != CanBuild::Yes
    {
        return None;
    }
    find_factory(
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
        true,
    )
}

/// [`player_factory_for_new_order`] reusing a prebuilt [`FactoryRoster`] for
/// `owner` across multiple candidate checks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn player_factory_for_new_order_among(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    roster: &FactoryRoster<'_>,
    obj: &ObjectType,
) -> Option<u64> {
    if !rules.ares_form() {
        let double_owned = session.rule_policy().double_owned();
        if get_ownable(obj, rules, double_owned) & roster.online_ownable_for(obj, double_owned) == 0
        {
            return None;
        }
    }
    if can_build_with_roster(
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
        roster,
        obj,
        false,
        false,
    ) != CanBuild::Yes
    {
        return None;
    }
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
        roster,
        obj,
        false,
        true,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn can_build_with_roster(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    roster: &FactoryRoster<'_>,
    obj: &ObjectType,
    skip_tech: bool,
    count_in_production: bool,
) -> CanBuild {
    if rules.ares_form() {
        return can_build(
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
            skip_tech,
            count_in_production,
        );
    }
    if brutal_vera_bans_civilian(houses, session.rule_policy(), owner, obj) {
        return CanBuild::No;
    }
    let trainer = debug_flags_for(session, debug_tools, houses, owner);
    if trainer.tech_all {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    if session.game_options().bans.bans_type(obj) {
        return CanBuild::No;
    }
    if module_refuses_production(houses, triggers, rules, owner, obj)
        || ext_module_forbids(houses, ext_modules, rules, owner, obj)
    {
        return CanBuild::No;
    }
    if skip_tech
        || ext_module_ignores_prerequisites(houses, ext_modules, owner)
        || module_grants_production(houses, triggers, rules, owner, obj)
    {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    let Some(house) = houses.get(&owner) else {
        return CanBuild::No;
    };
    let player_rules = house.uses_player_rules(session.rule_policy());
    let override_on_map = obj.prerequisite_override.iter().any(|&entry| match entry {
        Prerequisite::Building(index) => roster.has_active_building(index),
        Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
    });
    if override_on_map
        || crate::sim::secret_lab::house_grants(entities, interner, rules, house, obj)
    {
        return build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            count_in_production,
        );
    }
    let type_tech_level = type_tech_levels.get(obj);
    if type_tech_level == -1 || !house.has_stolen_tech_for(obj) {
        return CanBuild::No;
    }
    let house_bit = roster.house_bit;
    let required = obj.required_houses_mask(rules);
    if required != u32::MAX && required & house_bit == 0 {
        return CanBuild::No;
    }
    let forbidden = obj.forbidden_houses_mask(rules);
    if forbidden != u32::MAX && forbidden & house_bit != 0 {
        return CanBuild::No;
    }
    if !session.game_options().super_weapons
        && obj.category == ObjectCategory::Building
        && let Some(super_weapon) = obj.super_weapon.as_deref()
        && !rules.is_build_tech(&obj.id)
        && rules
            .super_weapon(super_weapon)
            .is_some_and(|super_weapon| super_weapon.disableable_from_shell)
    {
        return CanBuild::No;
    }
    if type_tech_level > house.tech_level() && !trainer.tech_boost {
        return CanBuild::No;
    }
    if !player_rules {
        return CanBuild::Yes;
    }
    let has_prereqs = obj.prerequisite.iter().all(|&entry| match entry {
        Prerequisite::Group(group) => roster.prereq_group_met(group),
        Prerequisite::GenericGroup(_) => false,
        Prerequisite::Building(index) => {
            let Some(building_type) = rules.building_type_at(index) else {
                return false;
            };
            if building_type.building_upgrade().host().is_none() {
                roster.has_nonzero_building(index)
            } else {
                specific_prerequisite_on_map(entities, interner, rules, house, index)
            }
        }
    });
    if !has_prereqs {
        return CanBuild::No;
    }
    build_limit(
        entities,
        interner,
        production,
        session,
        houses,
        rules,
        owner,
        obj,
        count_in_production,
    )
}

/// VERA, for a Wasm module's house order (RFC 0001 6g): whether `owner`'s
/// player could choose `obj`, as [`can_build`]'s human arm asks it. A house
/// no human controls is answered Yes there without its prerequisites, so a
/// module's order adds the human arm's requirements and prerequisites
/// (`0x004F7BF1..0x004F7F52`) to CanBuild's own answer.
pub fn buildable_by_player(
    entities: &EntityStore,
    interner: &StringInterner,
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
    if can_build(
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
        return false;
    }
    if !rules.ares_form()
        && houses
            .get(&owner)
            .is_some_and(|house| house.bot_uses_player_economy(session.rule_policy()))
        && build_limit(
            entities,
            interner,
            production,
            session,
            houses,
            rules,
            owner,
            obj,
            true,
        ) == CanBuild::No
    {
        return false;
    }
    // RFC 0001 0.3.0: past CanBuild, a module's `IgnorePrerequisites` or
    // `ProductionAllowed` grant also lifts the player's prerequisites.
    if ext_module_ignores_prerequisites(houses, ext_modules, owner)
        || module_grants_production(houses, triggers, rules, owner, obj)
    {
        return true;
    }
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    match requirements_met(
        entities,
        interner,
        type_tech_levels,
        session,
        debug_tools,
        houses,
        rules,
        owner,
        house,
        obj,
    ) {
        RequirementStatus::Overridden => true,
        RequirementStatus::Complete => owns_prerequisites(entities, interner, rules, house, obj),
        _ => false,
    }
}

/// `HouseClass::CanBuild`'s qualification ahead of the prerequisites
/// (`0x004F7889..0x004F7BE5`, in the order [`can_build`] lists), which when
/// Ares plays is `HouseExt::ExtData::RequirementsMet @ 10021FF0`: the status
/// Ares's CanBuild (`10021B00`) and UpdateSecretLab's boon pick
/// (`sim::secret_lab`) ask. The variants keep Ares's order, which
/// PrereqValidate compares (`< Complete` refuses).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RequirementStatus {
    /// 0: `Prerequisite.RequiredTheaters` without the scenario's theater
    /// (Ares only). `TechnoType+0xC98`, its other source, only the
    /// constructor writes (0, `0x007113CC`).
    Unbuildable,
    /// 1: an owned `Prerequisite.Negative` entry (Ares), `RequiredHouses=`,
    /// `ForbiddenHouses=` or the disabled shell.
    Forbidden,
    /// 2: `Prerequisite.StolenTechs` (Ares), `TechLevel=-1`, stolen tech,
    /// FactoryOwners or the tech level.
    Incomplete,
    /// 3.
    Complete,
    /// 4: reverse engineered, an on-map `PrerequisiteOverride=` or a lab
    /// grant; the prerequisites are skipped.
    Overridden,
}

/// [`RequirementStatus`] of `obj` for `house` (owned by `owner`).
pub(crate) fn requirements_met(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    house: &HouseState,
    obj: &ObjectType,
) -> RequirementStatus {
    let trainer = debug_flags_for(session, debug_tools, houses, owner);
    let player_rules = house.uses_player_rules(session.rule_policy());
    let override_on_map = obj.prerequisite_override.iter().any(|&entry| {
        if rules.ares_form() {
            // Ares3.0 qualification10021FF0 calls
            // HouseOwnsAny100081E0 at100220C0, before its human/AI split.
            prerequisite_on_map(entities, interner, rules, house, entry)
        } else {
            // A negative stock-group code reads before the vanilla counter
            // array: the residual in `crate::rules::prerequisite`.
            match entry {
                Prerequisite::Building(index) => {
                    buildings_on_map(interner, rules, house, index) > 0
                }
                Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
            }
        }
    });
    // House4F78E4..4F7925 scans House+110 and calls459840. This
    // shortcut precedes all ordinary tech/country/prerequisite gates, for
    // humans and AI alike, and still asks the common build-limit owner.
    // Ares 3.0 RequirementsMet (10021FF0) opens with its own gates, in order:
    // the theater mask (Unbuildable), HouseOwnsAny100081E0 of the
    // Prerequisite.Negative list (Forbidden), the house's ReverseEngineered
    // list (`sim::reverse_engineering`, Overridden) and the HouseExt
    // StolenTech bits (+0x40) Prerequisite.StolenTechs needs (Incomplete).
    let ares = rules.ares_form();
    if ares {
        let prerequisites = obj.techno_combat().prerequisites();
        if !prerequisites.admits_theater(session.theater()) {
            return RequirementStatus::Unbuildable;
        }
        if prerequisites
            .negatives()
            .iter()
            .any(|&entry| prerequisite_on_map(entities, interner, rules, house, entry))
        {
            return RequirementStatus::Forbidden;
        }
        if house.has_ares_reverse_engineered(obj.category, &obj.id) {
            return RequirementStatus::Overridden;
        }
        if !house.has_ares_stolen_techs(prerequisites.required_stolen_techs()) {
            return RequirementStatus::Incomplete;
        }
    }
    if override_on_map
        || crate::sim::secret_lab::house_grants(entities, interner, rules, house, obj)
    {
        return RequirementStatus::Overridden;
    }
    // `0x004F7976..0x004F79E2`: each `RequiresStolen*Tech=` needs the
    // house's stolen-tech byte, which a spy's BuildTech infiltration sets.
    let type_tech_level = type_tech_levels.get(obj);
    // Installed qualification100220FE calls10020AD0, the same session-
    // aware human predicate; only its human/bot-economy arm rejects TechLevel=-1.
    let rejects_negative_tech =
        !rules.ares_form() || player_rules || house.bot_uses_player_economy(session.rule_policy());
    if (type_tech_level == -1 && rejects_negative_tech) || !house.has_stolen_tech_for(obj) {
        return RequirementStatus::Incomplete;
    }
    let house_bit =
        crate::sim::ai_buildable::house_country_bit(rules, interner.resolve(house.house_type_id()));
    let required = obj.required_houses_mask(rules);
    if required != u32::MAX && required & house_bit == 0 {
        return RequirementStatus::Forbidden;
    }
    // CanBuild4F7A7D treats raw-1 as its skip sentinel, even when a
    // nonempty authored list actually resolved to all32 Country bits.
    let forbidden = obj.forbidden_houses_mask(rules);
    if forbidden != u32::MAX && forbidden & house_bit != 0 {
        return RequirementStatus::Forbidden;
    }
    if ares && !crate::sim::factory_owners::qualifies(entities, interner, rules, house, obj) {
        return RequirementStatus::Incomplete;
    }
    // Ares disabled-shell predicate10021A00..10021A6A bypasses this
    // skirmish-shell restriction in mode0, before inspecting the Type.
    if (!rules.ares_form() || session.rule_policy().uses_room_options())
        && !session.game_options().super_weapons
        && obj.category == ObjectCategory::Building
        && let Some(super_weapon) = obj.super_weapon.as_deref()
        && !rules.is_build_tech(&obj.id)
        && rules
            .super_weapon(super_weapon)
            .is_some_and(|super_weapon| super_weapon.disableable_from_shell)
    {
        return RequirementStatus::Forbidden;
    }
    let exceeds_tech_level = type_tech_level > house.tech_level() && !trainer.tech_boost;
    if exceeds_tech_level {
        return RequirementStatus::Incomplete;
    }
    RequirementStatus::Complete
}

/// Whether `house` has every `Prerequisite=` entry of `obj` on the map
/// ([`prerequisite_on_map`]; an empty list is met): CanBuild's human arm, and
/// when Ares plays the power plant filter `0x10021CA0` of `sim::ai_base_building`.
/// That filter asks HouseOwnsAll `0x10008110` of each of the type's
/// prerequisite lists (TechnoTypeExt `+0x40`,
/// `ObjectType::ares_prerequisite_lists`) and is met by any one; the same
/// `PrerequisitesMet @ 10021CA0` is CanBuild's human arm under Ares
/// (PrereqValidate10021B00).
pub fn owns_prerequisites(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> bool {
    let on_map = |list: &[Prerequisite]| {
        list.iter()
            .all(|&entry| prerequisite_on_map(entities, interner, rules, house, entry))
    };
    if rules.ares_form() {
        obj.ares_prerequisite_lists().any(on_map)
    } else {
        on_map(obj.prerequisite.as_slice())
    }
}

/// Ares `TechnoTypeExt::ExtData::CanBeBuiltAt @ 1003D9A0`: an explicit
/// `BuiltAt=` list names `factory`'s type; an empty one admits any factory
/// type that is not `Factory.ExplicitOnly=`. No country aliases.
pub(crate) fn ares_can_be_built_at(
    rules: &RuleSet,
    product: &ObjectType,
    factory: &ObjectType,
) -> bool {
    if product.built_at().is_empty() {
        return !factory.factory_explicit_only();
    }
    rules
        .type_array_index(ObjectCategory::Building, &factory.id)
        .is_some_and(|index| product.built_at().contains(&index))
}

/// One `Prerequisite=` entry of CanBuild's human arm
/// (`0x004F7C01..0x004F7E5E`). A group is met by any member of its
/// `[General] Prerequisite*` list on the map (`HouseClass+0x5550` above
/// zero), never by an empty list; `PROC` also by an on-map
/// `PrerequisiteProcAlternate=` unit (`+0x5564`, `0x004F7DB0..0x004F7DCE`), a
/// Slave Miner in retail. An ordinary BuildingType is met while its on-map
/// count is not zero (`0x004F7E50..0x004F7E5E`). A BuildingType with nonempty
/// `PowersUpBuilding=` instead asks only the last eligible House building's
/// three installed types (`0x004F7DF8..0x004F7E4E`).
/// Ares3.0 HouseOwnsAll10008110 and HouseOwnsAny100081E0 use retained
/// generic definitions, then Specific100082B0 for each direct/member building
/// and CountOwnedNow100032F0 for runtime alternates. Saved executable controls:
/// `tools/rules_oracle/ares_prerequisites.json`.
pub fn prerequisite_on_map(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    entry: Prerequisite,
) -> bool {
    if rules.ares_form()
        && let Some(group) = rules.ares_prerequisite_group(entry)
    {
        // Ares3.0 HouseOwnsAll10008110/Any100081E0 call Specific100082B0
        // for each immediate building member; generic codes do not recurse.
        return group.members().iter().any(|member| match *member {
            Prerequisite::Building(index) => {
                specific_prerequisite_on_map(entities, interner, rules, house, index)
            }
            Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
        }) || group.alternates().iter().any(|alternate| {
            interner.get(alternate.id()).is_some_and(|id| {
                // CountOwnedNow100032F0 reads ctor-to-dtor tracking. Limbo
                // does not remove it;1000819F tests nonzero, not positive.
                house
                    .tracking()
                    .owned_count(EntityCategory::from(alternate.category()), id)
                    != 0
            })
        });
    }
    let group = match entry {
        Prerequisite::Building(index) => {
            return specific_prerequisite_on_map(entities, interner, rules, house, index);
        }
        Prerequisite::Group(group) => group,
        Prerequisite::GenericGroup(_) => return false,
    };
    rules
        .prerequisite_list(group)
        .iter()
        .any(|member| match *member {
            Prerequisite::Building(index) => buildings_on_map(interner, rules, house, index) > 0,
            // A group's code reads before the counter array: the residual in
            // `crate::rules::prerequisite`.
            Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
        })
        || (group == PrerequisiteGroup::Proc
            && rules
                .general
                .prerequisite_proc_alternate
                .as_deref()
                .and_then(|unit| rules.object_in_category(ObjectCategory::Vehicle, unit))
                .and_then(|unit| interner.get(&unit.id))
                .is_some_and(|unit| house.tracking().active_count(EntityCategory::Unit, unit) > 0))
}

/// One building reference in gamemd4F7DF8..4F7E5E, or Ares3.0
/// HouseOwnsSpecific100082B0. Generic members call this same owner.
fn specific_prerequisite_on_map(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    index: i32,
) -> bool {
    let Some(building_type) = rules.building_type_at(index) else {
        return false;
    };
    let count = buildings_on_map(interner, rules, house, index);
    if rules.ares_form() && count > 0 {
        // Ares HouseOwnsSpecific100082B0 accepts a positive direct/member
        // count before PowersUpBuilding, including a separately on-map upgrade.
        return true;
    }
    if building_type.building_upgrade().host().is_none() {
        return !rules.ares_form() && count != 0;
    }
    let Some(type_id) = interner.get(&building_type.id) else {
        return false;
    };
    if rules.ares_form() {
        // Ares HouseOwnsSpecific100082B0 resolves the declared host, requires
        // its active count>0, then scans every House+6C building of that type. It reads
        // all three installed slots and no HP/limbo/online/Selling/count gate.
        let Some(host) = building_type
            .building_upgrade()
            .host()
            .and_then(|name| rules.ares_find_building(name))
            .and_then(|index| rules.building_type_at(index))
            .and_then(|host| interner.get(&host.id))
        else {
            return false;
        };
        if house
            .tracking()
            .active_count(EntityCategory::Structure, host)
            <= 0
        {
            return false;
        }
        return matching_installed_upgrades(entities, house, host, type_id)
            .next()
            .is_some();
    }
    // Steam gamemd:4F7DF8..4F7E4E walks House+6C backwards, skips only limbo,
    // offline and either Selling selector, then checks all three
    // Building+5EC types. A miss stops; count/host type/HP are unread.
    let selling = MissionId::from_known(MissionType::Selling);
    house
        .base_projection()
        .buildings()
        .iter()
        .rev()
        .filter_map(|&id| entities.get_with_hot(id))
        .find(|(building, hot)| {
            !hot.status().in_limbo()
                && building.building_online()
                && hot.mission().current() != selling
                && hot.mission().queued() != selling
        })
        .is_some_and(|(building, _)| {
            building
                .building_upgrades()
                .types()
                .contains(&Some(type_id))
        })
}

/// The house's on-map count of BuildingType `index` (`HouseClass+0x5550`).
fn buildings_on_map(
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    index: i32,
) -> i32 {
    rules
        .building_type_at(index)
        .and_then(|building| interner.get(&building.id))
        .map_or(0, |type_id| {
            let active = house
                .tracking()
                .active_count(EntityCategory::Structure, type_id);
            if rules.phobos() {
                active.saturating_add(house.phobos_limbo_building_count(type_id))
            } else {
                active
            }
        })
}

/// The shared installed-slot traversal: Specific100082B0 owns its active-host
///gate; CountOwned10020AF0 does not. Neither checks count/limbo/power/Selling.
pub(super) fn matching_installed_upgrades<'a>(
    entities: &'a EntityStore,
    house: &'a HouseState,
    host: InternedId,
    upgrade: InternedId,
) -> impl Iterator<Item = &'a Option<InternedId>> {
    house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| entities.get(id))
        .filter(move |building| building.type_ref() == host)
        .flat_map(|building| building.building_upgrades().types().iter())
        .filter(move |&&entry| entry == Some(upgrade))
}

/// Installed Ares CountOwned10020AF0. Counter values remain authoritative in
///HouseTracking; conversion partners and installed slots are queried, not cached.
fn ares_owned_build_limit_count(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &HouseState,
    obj: &ObjectType,
) -> i32 {
    let tracked = |category, id: &str| {
        interner
            .get(id)
            .map_or(0, |id| house.tracking().owned_count(category, id))
    };
    if obj.category == ObjectCategory::Building
        && let Some(host) = obj.building_upgrade().host()
    {
        let Some((host, upgrade)) = rules
            .ares_find_building(host)
            .and_then(|index| rules.building_type_at(index))
            .and_then(|host| interner.get(&host.id))
            .zip(interner.get(&obj.id))
        else {
            return 0;
        };
        return matching_installed_upgrades(entities, house, host, upgrade)
            .fold(0_i32, |count, _| count.wrapping_add(1));
    }
    // Ares CountOwned10020C23..10020C81 keeps the original Infantry
    // VehicleThief census. The existing Unit+338 owner supplies this count.
    let limbo = if rules.phobos() && obj.category == ObjectCategory::Building {
        interner
            .get(&obj.id)
            .map_or(0, |id| house.phobos_limbo_building_count(id))
    } else {
        0
    };
    let own = tracked(EntityCategory::from(obj.category), &obj.id)
        .wrapping_add(captured_vehicle_thief_count(entities, rules, house.name(), obj))
        .wrapping_add(limbo);
    let converted = match obj.category {
        ObjectCategory::Building => obj
            .undeploys_into
            .as_deref()
            .and_then(|id| rules.object_in_category(ObjectCategory::Vehicle, id)),
        ObjectCategory::Vehicle => obj
            .deploys_into
            .as_deref()
            .and_then(|id| rules.object_in_category(ObjectCategory::Building, id)),
        ObjectCategory::Infantry | ObjectCategory::Aircraft => None,
    };
    own.wrapping_add(converted.map_or(0, |converted| {
        tracked(EntityCategory::from(converted.category), &converted.id)
    }))
}

/// Ares `HouseExt::BuildLimitRemaining` (inlined in CanBuild at
/// `10021BEB..10021C46` and in HouseClass_CanInstantiateTeam `100240D0`):
/// signed wrapping capacity left under `BuildLimit=`. A negative limit
/// counts what the house produced, zero or more what it owns now.
pub fn ares_build_limit_remaining(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> i32 {
    let limit = obj.build_limit;
    if limit < 0 {
        let produced = rules
            .type_array_index(obj.category, &obj.id)
            .zip(houses.get(&owner))
            .map_or(0, |(index, house)| {
                house.produced_count(obj.category, index)
            });
        limit.wrapping_add(produced).wrapping_neg()
    } else {
        let owned = houses.get(&owner).map_or(0, |house| {
            ares_owned_build_limit_count(entities, interner, rules, house, obj)
        });
        limit.wrapping_sub(owned)
    }
}

/// CanBuild's build limit (`0x004F7F9E..0x004F8357`): a type at or over
/// its positive `BuildLimit=` by the house's tracked count
/// (`HouseTracking::owned_count`) is at its limit, unless
/// `count_in_production` and one of the house's factories holds one
/// (`FactoryClass::Get_Object @ 0x004CA160`), which is Yes. For infantry the
/// factory scan runs only when the count equals the limit exactly.
fn build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    count_in_production: bool,
) -> CanBuild {
    let base = (|| -> CanBuild {
    let limit = obj.build_limit;
    let ares = rules.ares_form();
    if ares
        && houses.get(&owner).is_some_and(|house| {
            !house.uses_player_economy_or_combat_rules(session.rule_policy())
                && rules.ares_ai_bypasses_build_limit(house.difficulty().table_index())
        })
    {
        //10021BD2..10021BE9 consult the retained RulesExt difficulty slot,
        //including limit-only calls. Humans never receive this bypass.
        return CanBuild::Yes;
    }
    let type_id = interner.get(&obj.id);
    let held_in_factory = || {
        type_id.is_some_and(|type_id| {
            production
                .factories()
                .holders_insertion_ordered()
                .any(|(_, factory)| {
                    factory.owner() == owner
                        && factory.category().object_category() == obj.category
                        && factory.object().is_some_and(|object| {
                            object.type_id == type_id && object.entity_id.is_some()
                        })
                })
        })
    };
    if ares {
        // Installed CanBuild10021BEB..10021C46 uses signed wrapping
        // remaining capacity for every class. Its held-object exception also
        // admits Infantry above the limit, unlike the original
        // gamemd-specific class branch below.
        let remaining = ares_build_limit_remaining(entities, interner, houses, rules, owner, obj);
        if limit > 0 && remaining <= 0 {
            return if count_in_production && held_in_factory() {
                CanBuild::Yes
            } else {
                CanBuild::AtLimit
            };
        }
        if remaining > 0 {
            CanBuild::Yes
        } else {
            CanBuild::No
        }
    } else {
        let owned = type_id
            .zip(houses.get(&owner))
            .map_or(0, |(type_id, house)| {
                let tracked = house
                    .tracking()
                    .owned_count(EntityCategory::from(obj.category), type_id);
                let limbo = if rules.phobos() && obj.category == ObjectCategory::Building {
                    house.phobos_limbo_building_count(type_id)
                } else {
                    0
                };
                tracked.wrapping_add(limbo)
            })
            .wrapping_add(captured_vehicle_thief_count(entities, rules, owner, obj));
        let produced = || {
            rules
                .type_array_index(obj.category, &obj.id)
                .zip(houses.get(&owner))
                .map_or(0, |(index, house)| {
                    house.produced_count(obj.category, index)
                })
        };
        //4F7FD6/4F80A1/4F81D0/4F829B use the retained produced counter;
        //CDQ/XOR/SUB keeps INT_MIN's magnitude negative. The owner/corpus is
        //tools/can_build_produced_history, shared with Record4FB6B0.
        if limit < 1 {
            if produced() >= limit.wrapping_abs() {
                return CanBuild::No;
            }
            if obj.category != ObjectCategory::Infantry {
                return CanBuild::Yes;
            }
        }
        if type_id.is_none() || limit < 1 || owned < limit {
            return CanBuild::Yes;
        }
        if !count_in_production || (obj.category == ObjectCategory::Infantry && owned != limit) {
            return CanBuild::AtLimit;
        }
        if held_in_factory() {
            CanBuild::Yes
        } else {
            CanBuild::AtLimit
        }
    }
    })();
    if base == CanBuild::No {
        return base;
    }
    if rules.phobos()
        && build_limit_group_reached(entities, interner, production, houses, rules, owner, obj)
    {
        return CanBuild::AtLimit;
    }
    base
}

/// CheckBuildLimit for house `owner` and type `obj`: gamemd's own body
/// ([`stock_check_build_limit`]), or the Ares hook that replaces the whole of
/// it when Ares plays ([`ares_check_build_limit`]).
pub(crate) fn check_build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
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
    let base = if rules.ares_form() {
        ares_check_build_limit(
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
    } else {
        stock_check_build_limit(entities, interner, production, houses, rules, owner, obj)
    };
    base || (rules.phobos()
        && build_limit_group_reached(entities, interner, production, houses, rules, owner, obj))
}

/// `HouseClass::CheckBuildLimit @ 0x0050B370`: whether `owner` is at its
/// limit for one more `obj`, counting what its factory for the type's strip
/// holds (`FactoryRegistry::count_total`; both structure strips count the
/// Buildings factory, `0x0050B3B9`).
///
/// An `AirportBound=` aircraft is limited by the house's AirportDocks
/// ([`HouseTracking::airport_docks`]) alone: the `[General] PadAircraft=`
/// aircraft on the map (`+0x558C`) and in that factory must stay below it
/// (`0x0050B570..0x0050B5EB`); its `BuildLimit=` is not read. Any other
/// type with a `BuildLimit=` below 1 is at its limit once the limit's
/// magnitude is reached by what the house produced and what the factory
/// holds; with a positive one, once the
/// tracked count (`owned_count`) and the factory's reach it. An infantry
/// `VehicleThief=` adds the units that hold one (`0x0050B4C4..0x0050B506`).
fn stock_check_build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> bool {
    let strip = primary_factory_category(obj);
    if obj.category == ObjectCategory::Aircraft && obj.airport_bound {
        return airport_docks_full(interner, production, houses, rules, owner, strip);
    }
    let limit = obj.build_limit;
    let type_id = interner.get(&obj.id);
    let queued = type_id.map_or(0, |type_id| production.count_total(owner, strip, type_id));
    if limit < 1 {
        // 50B405/48B/537/60B use the same retained produced item as
        // CanBuild, add Factory CountTotal with ADD32, then compare signed.
        let produced = rules
            .type_array_index(obj.category, &obj.id)
            .zip(houses.get(&owner))
            .map_or(0, |(index, house)| {
                house.produced_count(obj.category, index)
            });
        return produced.wrapping_add(queued) >= limit.wrapping_abs();
    }
    let owned = type_id
        .zip(houses.get(&owner))
        .map_or(0, |(type_id, house)| {
            let tracked = house
                .tracking()
                .owned_count(EntityCategory::from(obj.category), type_id);
            let limbo = if rules.phobos() && obj.category == ObjectCategory::Building {
                house.phobos_limbo_building_count(type_id)
            } else {
                0
            };
            tracked.wrapping_add(limbo)
        });
    owned
        .wrapping_add(captured_vehicle_thief_count(entities, rules, owner, obj))
        .wrapping_add(queued)
        >= limit
}

/// When Ares plays, hook `0x0050B370` (HouseClass_ShouldDisableCameo, Ares.dll
/// `10024F80`) replaces the whole of CheckBuildLimit and returns at
/// `0x0050B669`, for every caller. It counts what the house's primary factory
/// for the type holds (GetPrimaryFactory `0x00500510` with BuildCat DontCare,
/// the Buildings factory for every structure). An `AirportBound=` aircraft is
/// still at its limit once the `[General] PadAircraft=` aircraft present and
/// queued reach the AirportDocks, but otherwise goes on to its `BuildLimit=`.
/// Under a positive limit the object that factory holds counts once less, as
/// the house's counters hold it too. The type is at its limit when
/// [`ares_build_limit_remaining`] less that count is not positive, and
/// otherwise unless the shared search `10020D40`, with Ares CanBuild's
/// arguments, finds a usable factory.
fn ares_check_build_limit(
    entities: &EntityStore,
    interner: &StringInterner,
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
    let strip = primary_factory_category(obj);
    if obj.category == ObjectCategory::Aircraft
        && obj.airport_bound
        && airport_docks_full(interner, production, houses, rules, owner, strip)
    {
        return true;
    }
    let factories = production.factories();
    let queued = interner.get(&obj.id).map_or(0, |type_id| {
        let total = production.count_total(owner, strip, type_id);
        let held = obj.build_limit > 0
            && factories
                .view(owner, strip)
                .and_then(|factory| factory.object)
                .is_some_and(|object| object.type_id == type_id);
        if held { total.wrapping_sub(1) } else { total }
    });
    ares_build_limit_remaining(entities, interner, houses, rules, owner, obj).wrapping_sub(queued)
        <= 0
        || !matches!(
            query_factory(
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
                true,
                true,
                false,
                true
            ),
            FactorySearch::Online(_) | FactorySearch::Primary(_)
        )
}

/// The House factory that GetPrimaryFactory `0x00500510` answers for `obj`'s
/// kind with BuildCat DontCare: the Buildings factory for every structure.
/// CheckBuildLimit counts it (`0x0050B3B9`; Ares' hook asks the same one),
/// and StripClass::Draw's count badge asks it what it holds (BuildCat 0 at
/// `0x006A9C52`, call at `0x006A9C67`).
pub fn primary_factory_category(obj: &ObjectType) -> super::ProductionCategory {
    match obj.category {
        ObjectCategory::Building => super::ProductionCategory::Building,
        _ => super::production_tech::production_category_for_object(obj),
    }
}

/// CheckBuildLimit's `AirportBound=` arm (`0x0050B570..0x0050B5EB`, kept by
/// Ares `10024F80`): the `[General] PadAircraft=` aircraft on the map
/// (`+0x558C`) and in the house's factory for `strip` have reached its
/// AirportDocks ([`HouseTracking::airport_docks`]).
fn airport_docks_full(
    interner: &StringInterner,
    production: &ProductionState,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    strip: super::ProductionCategory,
) -> bool {
    let tracking = houses.get(&owner).map(HouseState::tracking);
    let pads = rules
        .general
        .pad_aircraft_types
        .iter()
        .filter_map(|name| rules.object_in_category(ObjectCategory::Aircraft, name))
        .map(|pad| {
            let type_id = interner.get(&pad.id);
            let on_map = type_id.zip(tracking).map_or(0, |(type_id, tracking)| {
                tracking.active_count(EntityCategory::Aircraft, type_id)
            });
            let in_factory =
                type_id.map_or(0, |type_id| production.count_total(owner, strip, type_id));
            on_map.wrapping_add(in_factory)
        })
        .fold(0, i32::wrapping_add);
    pads >= tracking.map_or(0, HouseTracking::airport_docks)
}

/// The shared Unit census in House::CanBuild4F80E6..4F8128 and
/// CheckBuildLimit50B4C4..50B506 (retail gamemd.exe). Both include limbo
/// and pending destruction; only owner and retained InfantryType index are
/// tested. The entity store owns membership; no second counter is needed.
fn captured_vehicle_thief_count(
    entities: &EntityStore,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> i32 {
    if obj.category == ObjectCategory::Infantry && obj.vehicle_thief {
        rules
            .type_array_index(ObjectCategory::Infantry, &obj.id)
            .map_or(0, |index| {
                entities
                    .values()
                    .filter(|entity| {
                        entity.category().is_unit()
                            && entity.owner() == owner
                            && entity.seldom.capture_infantry_type_index.get() == index
                    })
                    .fold(0i32, |count, _| count.wrapping_add(1))
            })
    } else {
        0
    }
}

impl Simulation {
    /// [`object_find_factory`] for the client, which holds the world.
    pub fn object_find_factory(
        &self,
        rules: &RuleSet,
        object_id: u64,
        skip_busy_airfield: bool,
        require_online: bool,
    ) -> Option<u64> {
        object_find_factory(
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
            object_id,
            skip_busy_airfield,
            require_online,
        )
    }

    pub(crate) fn ready_product_factory(&self, rules: &RuleSet, held: u64) -> Option<Option<u64>> {
        ready_product_factory(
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
            held,
        )
    }

    /// [`find_factory`] for the client, which holds the world.
    pub fn find_factory(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        obj: &ObjectType,
        skip_busy_airfield: bool,
        require_online: bool,
        require_can_build: bool,
    ) -> Option<u64> {
        find_factory(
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
            skip_busy_airfield,
            require_online,
            require_can_build,
        )
    }

    /// Native `Observation::eligible_producers` / `eligible_factories`: every
    /// own factory the 5F7900 scan admits for `obj`, in native house building
    /// order, with skip_busy_airfield=false, require_online=true and
    /// require_can_build=true (mirrors production::available_factories).
    /// External adapters must restrict the queried owner to the authorised
    /// house; this returns native candidates, not a strategic factory choice.
    pub fn eligible_factories(&self, rules: &RuleSet, owner: InternedId, obj: &ObjectType) -> Vec<u64> {
        available_factories(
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
            false,
            true,
            true,
        )
    }
}

/// ObjectClass::FindFactory5F5C20 resolves this object's actual type and owner,
/// then calls TypeFindFactory5F7900 without the CanBuild gate. Both the ready
/// cameo6AB31A and the PLACE receiver4FB1DA use (0,0); mobile delivery uses
/// (0,1), with an aircraft-only (1,1) retry. Source: cameo_order.md's retained
/// ready-building histories and the existing factory output oracle.
pub(crate) fn object_find_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    object_id: u64,
    skip_busy_airfield: bool,
    require_online: bool,
) -> Option<u64> {
    let object = entities.get(object_id)?;
    let object_type = entity_object_type(interner, object, rules)?;
    find_factory(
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
        object.owner(),
        object_type,
        skip_busy_airfield,
        require_online,
        false,
    )
}

/// What `HouseExt::FindFactory` (Ares.dll `10020D40`) finds for an object's
/// type among its owner's factories ([`ares_object_factory`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AresObjectFactory {
    /// No factory fits (state 1).
    Missing,
    /// Only factories without power or deactivated fit (state 2).
    Unpowered,
    /// A factory that fits, the primary first (states 3 and 4).
    Found(u64),
}

/// Ares' sidebar cameo click asks `HouseExt::FindFactory(owner, type, false,
/// true, false, true)` (`10020D40`) for the ready product `object_id` itself
/// (SidebarClass_ProcessCameoClick_Power, Ares.dll `10025170`, hook
/// `0x006AB312`, in place of the stock `FindFactory(0, 0)`): any fitting
/// factory without power or deactivated only counts as
/// [`AresObjectFactory::Unpowered`], and the first powered one or the
/// primary answers.
pub fn ares_object_factory(sim: &Simulation, rules: &RuleSet, object_id: u64) -> AresObjectFactory {
    ares_factory_for_product(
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
        object_id,
    )
}

/// The factory a ready cameo's click places `held` from: the product's
/// `ObjectClass::FindFactory(0, 0)` (`0x005F5C20`, called at `0x006AB31A`),
/// or with Ares `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)`
/// (SidebarClass_ProcessCameoClick_Power, Ares.dll `10025170`, hook
/// `0x006AB312`). None where Ares ends the click because only factories
/// without power fit (`0x006AB95A`): no abandon and no EVA follow.
pub fn ready_cameo_factory(sim: &Simulation, rules: &RuleSet, held: u64) -> Option<Option<u64>> {
    sim.ready_product_factory(rules, held)
}

fn ares_factory_for_product(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    object_id: u64,
) -> AresObjectFactory {
    let Some(object) = entities.get(object_id) else {
        return AresObjectFactory::Missing;
    };
    let Some(object_type) = entity_object_type(interner, object, rules) else {
        return AresObjectFactory::Missing;
    };
    match query_factory(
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
        object.owner(),
        object_type,
        false,
        true,
        false,
        true,
    ) {
        FactorySearch::Online(id) | FactorySearch::Primary(id) => AresObjectFactory::Found(id),
        FactorySearch::Offline => AresObjectFactory::Unpowered,
        FactorySearch::Missing | FactorySearch::BuildLimitRefused => AresObjectFactory::Missing,
    }
}

fn ready_product_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    held: u64,
) -> Option<Option<u64>> {
    if !rules.ares_form() {
        return Some(object_find_factory(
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
            held,
            false,
            false,
        ));
    }
    match ares_factory_for_product(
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
        held,
    ) {
        AresObjectFactory::Unpowered => None,
        AresObjectFactory::Missing => Some(None),
        AresObjectFactory::Found(id) => Some(Some(id)),
    }
}

/// Original ObjectType5F7900, scanned in House+6C insertion order. A first
/// eligible primary wins; without one, return the last eligible building.
/// Human PLACE4FB1DA retains this transient identity through its radio/release
/// path. Existing null-test callers consume this same result.
pub fn find_factory(
    entities: &EntityStore,
    interner: &StringInterner,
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
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
) -> Option<u64> {
    query_factory(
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
        skip_busy_airfield,
        require_online,
        require_can_build,
        false,
    )
    .available_factory()
}

/// The shared factory search preserves the distinction needed by Ares
/// CanBuild10021BB5: status0/1 refuses,2 is unavailable,3/4 is available.
/// Existing object/production consumers take only its available pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FactorySearch {
    Missing,
    BuildLimitRefused,
    Offline,
    Online(u64),
    Primary(u64),
}

impl FactorySearch {
    fn available_factory(self) -> Option<u64> {
        match self {
            Self::Online(id) | Self::Primary(id) => Some(id),
            _ => None,
        }
    }
}

// Power can be restored while a temporal effect is still active. The yard
// remains a producer for existing orders but cannot work on them until release.
fn factory_online(building: &crate::sim::game_entity::GameEntity, rules: &RuleSet) -> bool {
    building.building_online() && !(rules.fixes_original_bugs() && building.temporal().is_warped())
}

/// One building of a house that a FindFactory scan may pick for some type.
#[derive(Clone, Copy)]
struct FactoryCandidate<'a> {
    id: u64,
    building: &'a crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    building_type: &'a ObjectType,
    factory_type: FactoryType,
}

/// `house`'s buildings that pass the tests of the 5F7900 scan which do not
/// read the wanted type, in House+6C order: out of limbo, a factory of some
/// kind, and neither Selling selector.
fn factory_candidates<'a>(
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    house: &'a HouseState,
) -> impl Iterator<Item = FactoryCandidate<'a>> + 'a {
    let selling = MissionId::from_known(MissionType::Selling);
    house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(move |&id| {
            let (building, hot) = entities.get_with_hot(id)?;
            let status = hot.status();
            let building_type = entity_object_type(interner, building, rules)?;
            let factory_type = building_type.factory_type()?;
            (!status.in_limbo()
                && hot.mission().effective() != selling
                && hot.mission().queued() != selling)
                .then_some(FactoryCandidate {
                    id,
                    building,
                    status,
                    building_type,
                    factory_type,
                })
        })
}

/// VERA-only: one house's [`factory_candidates`] and cached on-map building
/// prerequisite bitsets, kept for a caller that asks FindFactory / CanBuild of
/// many types in a row while the world stands. It borrows the world, which
/// therefore cannot change under it.
pub(crate) struct FactoryRoster<'a> {
    candidates: Vec<FactoryCandidate<'a>>,
    house_bit: u32,
    /// Online factory ownable masks by slot:
    /// `0=Building`, `1=Infantry`, `2=Unit`, `3=NavalUnit`, `4=Aircraft`.
    online_ownable_owner: [u32; 5],
    online_ownable_all: [u32; 5],
    /// Bitset of `BuildingType` indices with `active_count > 0`.
    active_building_bits: Vec<u64>,
    /// Bitset of `BuildingType` indices with `active_count != 0`.
    nonzero_building_bits: Vec<u64>,
    /// Bitmask over `PrerequisiteGroup::ALL` (6 groups).
    prereq_groups_met: u8,
}

impl<'a> FactoryRoster<'a> {
    #[inline]
    fn slot_index(factory_type: FactoryType, naval_unit: bool) -> Option<usize> {
        match factory_type {
            FactoryType::BuildingType => (!naval_unit).then_some(0),
            FactoryType::InfantryType => (!naval_unit).then_some(1),
            FactoryType::UnitType => Some(if naval_unit { 3 } else { 2 }),
            FactoryType::AircraftType => Some(4),
        }
    }

    #[inline]
    fn prereq_group_bit(group: PrerequisiteGroup) -> u8 {
        match group {
            PrerequisiteGroup::Power => 1 << 0,
            PrerequisiteGroup::Factory => 1 << 1,
            PrerequisiteGroup::Barracks => 1 << 2,
            PrerequisiteGroup::Radar => 1 << 3,
            PrerequisiteGroup::Tech => 1 << 4,
            PrerequisiteGroup::Proc => 1 << 5,
        }
    }

    /// `None` for an owner without a House: its every search is empty.
    pub(crate) fn of(
        entities: &'a EntityStore,
        interner: &'a StringInterner,
        houses: &'a Houses,
        rules: &'a RuleSet,
        owner: InternedId,
    ) -> Option<Self> {
        let house = houses.get(&owner)?;
        let candidates: Vec<FactoryCandidate<'a>> =
            factory_candidates(entities, interner, rules, house).collect();
        let house_bit = crate::sim::ai_buildable::house_country_bit(
            rules,
            interner.resolve(house.house_type_id()),
        );
        let mut online_ownable_owner = [0u32; 5];
        let mut online_ownable_all = [0u32; 5];
        for cand in &candidates {
            if !factory_online(cand.building, rules) {
                continue;
            }
            let slot = match cand.factory_type {
                FactoryType::AircraftType => Some(4),
                _ => Self::slot_index(cand.factory_type, cand.building_type.naval),
            };
            if let Some(slot) = slot {
                online_ownable_owner[slot] |=
                    get_ownable(cand.building_type, rules, DoubleOwnedPolicy::OwnerMask);
                online_ownable_all[slot] |=
                    get_ownable(cand.building_type, rules, DoubleOwnedPolicy::AllCountries);
            }
        }
        let mut active_building_bits: Vec<u64> = Vec::new();
        let mut nonzero_building_bits: Vec<u64> = Vec::new();
        let mut building_counts: std::collections::BTreeMap<InternedId, i32> = house
            .tracking()
            .active_type_counts(EntityCategory::Structure)
            .collect();
        if rules.phobos() {
            for building in house.phobos_limbo_buildings() {
                let count = building_counts.entry(building.type_id).or_insert(0);
                *count = count.saturating_add(1);
            }
        }
        for (type_id, count) in building_counts {
            if count == 0 {
                continue;
            }
            let Some(ty) =
                interner.object_type_in_category(type_id, ObjectCategory::Building, rules)
            else {
                continue;
            };
            if ty.base_plan_type_index < 0 {
                continue;
            }
            let idx = ty.base_plan_type_index as usize;
            let word = idx / 64;
            let bit = 1u64 << (idx % 64);
            if nonzero_building_bits.len() <= word {
                nonzero_building_bits.resize(word + 1, 0);
                active_building_bits.resize(word + 1, 0);
            }
            nonzero_building_bits[word] |= bit;
            if count > 0 {
                active_building_bits[word] |= bit;
            }
        }
        let has_active = |bits: &[u64], index: i32| -> bool {
            let Ok(idx) = usize::try_from(index) else {
                return false;
            };
            bits.get(idx / 64)
                .is_some_and(|&w| (w & (1u64 << (idx % 64))) != 0)
        };
        let proc_alt = rules
            .general
            .prerequisite_proc_alternate
            .as_deref()
            .and_then(|unit| rules.object_in_category(ObjectCategory::Vehicle, unit))
            .and_then(|unit| interner.get(&unit.id))
            .is_some_and(|unit| house.tracking().active_count(EntityCategory::Unit, unit) > 0);
        let mut prereq_groups_met = 0u8;
        for group in PrerequisiteGroup::ALL {
            let met = rules
                .prerequisite_list(group)
                .iter()
                .any(|member| match *member {
                    Prerequisite::Building(index) => has_active(&active_building_bits, index),
                    Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
                })
                || (group == PrerequisiteGroup::Proc && proc_alt);
            if met {
                prereq_groups_met |= Self::prereq_group_bit(group);
            }
        }
        Some(Self {
            candidates,
            house_bit,
            online_ownable_owner,
            online_ownable_all,
            active_building_bits,
            nonzero_building_bits,
            prereq_groups_met,
        })
    }

    #[inline]
    fn online_ownable_for(&self, obj: &ObjectType, policy: DoubleOwnedPolicy) -> u32 {
        let factory_type = FactoryType::for_category(obj.category);
        let naval_unit = obj.category == ObjectCategory::Vehicle && obj.naval;
        let Some(slot) = Self::slot_index(factory_type, naval_unit) else {
            return 0;
        };
        match policy {
            DoubleOwnedPolicy::OwnerMask => self.online_ownable_owner[slot],
            DoubleOwnedPolicy::AllCountries => self.online_ownable_all[slot],
        }
    }

    #[inline]
    fn has_active_building(&self, index: i32) -> bool {
        let Ok(idx) = usize::try_from(index) else {
            return false;
        };
        self.active_building_bits
            .get(idx / 64)
            .is_some_and(|&w| (w & (1u64 << (idx % 64))) != 0)
    }

    #[inline]
    fn has_nonzero_building(&self, index: i32) -> bool {
        let Ok(idx) = usize::try_from(index) else {
            return false;
        };
        self.nonzero_building_bits
            .get(idx / 64)
            .is_some_and(|&w| (w & (1u64 << (idx % 64))) != 0)
    }

    #[inline]
    fn prereq_group_met(&self, group: PrerequisiteGroup) -> bool {
        (self.prereq_groups_met & Self::prereq_group_bit(group)) != 0
    }
}

/// [`find_factory`] for `owner`, asked of the `roster` built for that house.
pub(crate) fn find_factory_among(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    roster: &FactoryRoster<'_>,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
) -> Option<u64> {
    scan_factories(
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
        roster.candidates.iter().copied(),
        obj,
        skip_busy_airfield,
        require_online,
        require_can_build,
        false,
        None,
    )
    .available_factory()
}

/// One scan owner for stock5F7900 and the installed Ares10020D40 replacement.
/// Ares CanBuild asks stop_first=true; the object-type hook asks false and
/// retains the last eligible nonprimary, exactly as the stock route does.
fn query_factory(
    entities: &EntityStore,
    interner: &StringInterner,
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
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
    stop_first: bool,
) -> FactorySearch {
    let Some(house) = houses.get(&owner) else {
        return FactorySearch::Missing;
    };
    scan_factories(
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
        factory_candidates(entities, interner, rules, house),
        obj,
        skip_busy_airfield,
        require_online,
        require_can_build,
        stop_first,
        None,
    )
}

/// The 5F7900 scan over `owner`'s `candidates`, in their order.
fn scan_factories<'a>(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    candidates: impl Iterator<Item = FactoryCandidate<'a>>,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
    stop_first: bool,
    mut every: Option<&mut Vec<u64>>,
) -> FactorySearch {
    //10020D43..10020D7A asks the limit-only CanBuild once, before scanning.
    // The first flag bypasses qualification and this factory query, so this
    // does not recurse through either admission gate.
    let ares = rules.ares_form();
    if ares
        && require_can_build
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
            owner,
            obj,
            true,
            true,
        ) != CanBuild::Yes
    {
        return FactorySearch::BuildLimitRefused;
    }
    let factory_type = FactoryType::for_category(obj.category);
    let double_owned = session.rule_policy().double_owned();
    let ownable = get_ownable(obj, rules, double_owned);
    let naval_unit = obj.category == ObjectCategory::Vehicle && obj.naval;
    let mut cached_non_ares_limit: Option<bool> = None;
    let mut candidate = FactorySearch::Missing;
    for FactoryCandidate {
        id,
        building,
        status,
        building_type,
        factory_type: building_factory_type,
    } in candidates
    {
        if building_factory_type == factory_type
            && (rules.ares_form() || !require_online || factory_online(building, rules))
            && (rules.ares_form()
                || !require_can_build
                || if building.owner() == owner {
                    *cached_non_ares_limit.get_or_insert_with(|| {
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
                            true,
                            true,
                        ) == CanBuild::Yes
                    })
                } else {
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
                        building.owner(),
                        obj,
                        true,
                        true,
                    ) == CanBuild::Yes
                })
            && ownable & get_ownable(building_type, rules, double_owned) != 0
            && if !skip_busy_airfield
                && obj.category == ObjectCategory::Aircraft
                && !building.seldom.radio_contacts.is_empty()
            {
                // 0x005F79C7..0x005F79FB: unless arg1 skips it, an
                // AircraftType (`What_Am_I` 3) needs a free contact slot in a
                // factory In_Radio_Contact (0x0065AE30, 0x0065ADC0).
                building.seldom.radio_contacts.first_free().is_some()
            } else {
                // 0x005F7A09..0x005F7A49: a naval UnitType needs a naval
                // factory, anything else a non-naval one.
                building_type.naval == naval_unit
            }
        {
            if ares {
                //10020E65 ->1003D9A0.
                if !ares_can_be_built_at(rules, obj, building_type) {
                    continue;
                }
                //10020E73..10020E92 preserves offline availability separately
                // from an earlier online candidate; it cannot downgrade one.
                if require_online && (!factory_online(building, rules) || status.is_offline()) {
                    if !matches!(
                        candidate,
                        FactorySearch::Online(_) | FactorySearch::Primary(_)
                    ) {
                        candidate = FactorySearch::Offline;
                    }
                    continue;
                }
            }
            // VERA (`available_factories`): every factory the scan admits.
            if let Some(every) = every.as_deref_mut() {
                every.push(id);
                continue;
            }
            let primary = production.is_primary_factory(id);
            candidate = if primary {
                FactorySearch::Primary(id)
            } else {
                FactorySearch::Online(id)
            };
            if primary || (rules.ares_form() && stop_first) {
                break;
            }
        }
    }
    candidate
}

/// VERA-only (`PerFactoryQueues=yes`): every factory of `owner` that the
/// 5F7900 scan (Ares 10020D40 when Ares plays) admits for `obj` under these
/// terms, in house building order, where the scan answers only one. Same
/// admission as [`find_factory`]: Factory type, ownable bits, Naval, a free
/// dock unless `skip_busy_airfield`, Ares `BuiltAt=`, and with
/// `require_online` no offline (EMP, TogglePower, PoweredBy) factory.
pub(crate) fn available_factories(
    entities: &EntityStore,
    interner: &StringInterner,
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
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
) -> Vec<u64> {
    let mut every = Vec::new();
    if let Some(house) = houses.get(&owner) {
        scan_factories(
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
            factory_candidates(entities, interner, rules, house),
            obj,
            skip_busy_airfield,
            require_online,
            require_can_build,
            false,
            Some(&mut every),
        );
    }
    every
}

/// Building448070/448160's primary peer group: the same raw nonzero
/// BuildingType+EB8 Factory value (`0x004480D5`, `0x004481CB`) and the same
/// Naval byte (`0x004480DD..0x00448102`, `0x004481D3..0x004481F2`). Raw
/// Unit1 and UnitType40 are distinct groups although FindFactory accepts
/// neither as the other's exact Type.
pub fn same_primary_group(a: &ObjectType, b: &ObjectType) -> bool {
    a.factory_rtti() == b.factory_rtti() && a.naval == b.naval
}

/// Building448070, called from admitted Unlimbo4411B1 and ChangeOwner448C69:
/// a raw Factory of 0 returns at once (`0x0044807C..0x00448088`); otherwise
/// preserve an existing non-limbo primary of the same group, or make this
/// building primary. This is the lifecycle producer, not the fallback
/// choice returned by FindFactory. Exact `Factory=BuildingType` (raw 7) then
/// has its House determine the edge, whether or not it took the flag
/// (`0x0044812D..0x0044813D`, [`Simulation::determine_house_edge`]).
///
/// RESIDUAL: 448070 has no limbo gate; this port returns early for a
/// building in limbo, which ChangeOwner can pass (trigger Action36,
/// `trigger_change_all_house_objects`, has no limbo filter). Natively it can
/// take the flag, which Unlimbo clears again (`0x0044119C`), and a
/// `Factory=BuildingType` one runs DetermineEdge. No stock path is known to
/// leave a `Factory=BuildingType` building in limbo for Action36 to reach.
pub(crate) fn initialize_factory_primary(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) {
    let Some((building, status)) = entities.get_with_status(id) else {
        return;
    };
    if !building.category().is_structure() || status.in_limbo() {
        return;
    }
    let Some(ty) = entity_object_type(interner, building, rules) else {
        return;
    };
    if !ty.has_factory() {
        return;
    }
    let owner = building.owner();
    //4480B8..448114 walks House+6C, rather than choosing one retained ID.
    // A limbo primary does not prevent this admitted building becoming primary.
    let keep = houses.get(&owner).is_some_and(|house| {
        house
            .base_projection()
            .buildings()
            .iter()
            .any(|&candidate_id| {
                entities
                    .get_with_status(candidate_id)
                    .is_some_and(|(candidate, candidate_status)| {
                        !candidate_status.in_limbo()
                            && production.is_primary_factory(candidate_id)
                            && entity_object_type(interner, candidate, rules)
                                .is_some_and(|candidate_type| same_primary_group(candidate_type, ty))
                    })
            })
    });
    if !keep {
        production.mark_primary_factory(id);
    }
    if ty.factory_type() == Some(FactoryType::BuildingType) {
        determine_house_edge(
            playfield_bounds,
            entities,
            interner,
            &*production,
            houses,
            owner,
            id,
            rules,
        );
    }
}

/// Building WhatAction447210's ordinary factory self arm4472EC..447348.
/// Techno7000B9..7000E8 owns the separate lone-selected/current-player gate.
/// A current primary or InvisibleInGame factory answers Action0, not Action4.
/// Source: original gamemd.exe.
pub fn can_select_factory_primary(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
    id: u64,
) -> bool {
    entities.get(id).is_some_and(|building| {
        building.category().is_structure()
            && !production.is_primary_factory(id)
            && entity_object_type(interner, building, rules)
                .is_some_and(|ty| !ty.invisible_in_game && ty.has_factory())
    })
}

/// Building448160's manual primary toggle, reached by Event17 at4C71B9.
/// Setting clears matching non-limbo House peers and announces only for the
/// current player's House; a real queued duplicate clears the target instead.
/// The receiver owns its live-Building gate. There is no owner, limbo, online,
/// Selling or health admission in this native body. Returns control admission;
/// the resulting native+3D3 value is the existing owner's per-ID query.
/// Source: original gamemd.exe;
/// consumed controls: tools/spatial_oracle/building_manual_primary.json.
pub(crate) fn toggle_factory_primary(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) -> bool {
    // 0x00448170..0x00448178: a raw Factory of 0 changes nothing.
    let Some((owner, ty)) = entities.get(id).and_then(|building| {
        if !building.category().is_structure() {
            return None;
        }
        let ty = entity_object_type(interner, building, rules)?;
        ty.has_factory().then_some((building.owner(), ty))
    }) else {
        return false;
    };
    if production.is_primary_factory(id) {
        production.clear_primary_factory(id);
    } else {
        let Some(house) = houses.get(&owner) else {
            return false;
        };
        let peers: Vec<_> = house
            .base_projection()
            .buildings()
            .iter()
            .copied()
            .filter(|&peer| {
                entities
                    .get_with_status(peer)
                    .is_some_and(|(candidate, candidate_status)| {
                        !candidate_status.in_limbo()
                            && entity_object_type(interner, candidate, rules)
                                .is_some_and(|peer_type| same_primary_group(peer_type, ty))
                    })
            })
            .collect();
        for peer in peers {
            production.clear_primary_factory(peer);
        }
        production.mark_primary_factory(id);
        if house_is_human_player(session, &*houses, owner) {
            sounds.emit(SimSoundEvent::HouseEva {
                owner,
                event: "EVA_PrimaryBuildingSelected",
            });
        }
        if ty.factory_type() == Some(FactoryType::BuildingType) {
            //44822B..448241 is setting-only: old-primary clear jumps448246.
            // The ordinary GAWEAP(raw40) chain does not enter this branch.
            determine_house_edge(
                playfield_bounds,
                entities,
                interner,
                &*production,
                houses,
                owner,
                id,
                rules,
            );
        }
    }
    //44824C Mark(CHANGE) redraws and propagates palette/cloak presentation,
    // without the PlaceUp/PlaceDown occupancy arms (43FB0C[2]=43F9A6).
    // Healthy GAWEAP's inputs stay unchanged; existing live-frame owners
    // rebuild its rendering/label, without a separate dirty/primary mirror.
    // Wider cloak/flash/attached-Anim refresh remains outside this chain.
    true
}

/// `TechnoTypeClass::Get_Ownable @ 0x00711EC0` (vtable `+0x70` of every
/// TechnoType class): every house for a `DoubleOwned=` type outside a
/// campaign, else the `Owner=` houses (`+0x6CC`).
fn get_ownable(obj: &ObjectType, rules: &RuleSet, policy: DoubleOwnedPolicy) -> u32 {
    if obj.double_owned && policy == DoubleOwnedPolicy::AllCountries {
        return 0x7FFF_FFFF;
    }
    obj.owner_mask(rules)
}

#[cfg(all(test, tests_sim_production))]
#[path = "can_build_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_production))]
#[path = "can_build_produced_history_tests.rs"]
mod produced_history_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "can_build_factory_owners_tests.rs"]
mod factory_owners_tests;
