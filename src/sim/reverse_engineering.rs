//! Ares 3.0 reverse engineering. A victim ground at a
//! `ReverseEngineersVictims=` grinder records its type, or its
//! `ReversedAs=` type, with the grinder owner's House (HouseExt `+0x34`,
//! [`crate::sim::house_state::HouseState::record_ares_reverse_engineered`]).
//! That House then builds the type as though its requirements were met:
//! RequirementsMet (`10021FF0`) answers Overridden for a listed type, ahead
//! of PrerequisiteOverride and the Secret Lab (`production::can_build`).
//! Trigger event 78 reads the list (`sim::trigger_runtime_ares`), and a spy's
//! `SpyEffect.UndoReverseEngineer` empties it (`sim::spy_infiltration`).
//!
//! The two hooks sit in the PerCellProcess grinder arms, after the Eaten
//! arrival's refunds and Tag event 48 and before `EnterGrinderSound`
//! ([`Simulation::foot_per_cell_eaten`]):
//! - InfantryClass_UpdatePosition_EnteredGrinder (Ares.dll 100498D0, hook
//!   0x5198AD) and UnitClass_UpdatePosition_EnteredGrinder (1004C460, hook
//!   0x73A1BC) reverse engineer; when that recorded something, the victim
//!   owner's player hears `EVA_ReverseEngineeredInfantry` (or `...Vehicle`)
//!   and `EVA_NewTechnologyAcquired`, then the grinder's Tag raises Ares
//!   event 80 (this type, the victim as source) and 79 (anything).
//! - The vehicle arm then credits the grinder's owner its hijacker's refund
//!   (#368: the captor InfantryType, Techno `+0x338`, refunded to the
//!   vehicle's owner, `GetRefund` type vt+0xB8).
//!
//! No arm draws random numbers, writes a timer or detaches anything; the
//! Tag events may run trigger actions.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::TechnoTypeReference;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TagNote;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{CallFollowUp, SimSoundEvent};

#[cfg(all(test, tests_sim_p_s))]
#[path = "reverse_engineering_tests.rs"]
mod tests;

/// The grinder hooks' body (Ares.dll 100498D0, hook 0x5198AD; 1004C460,
/// hook 0x73A1BC) for `victim` entering the `Grinding=` building
/// `grinder`. Its Tag events and the hijacker refund after them, which
/// reads the owners their actions may change, are left for the caller in
/// that order, to apply when its call returns.
pub(crate) fn ares_entered_grinder(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    victim: u64,
    grinder: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(victim) else {
        return;
    };
    let victim_owner = entity.owner();
    let vehicle = entity.category().is_unit();
    let Some(victim_type) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if ares_reverse_engineer(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        &mut *houses,
        triggers,
        ext_modules,
        grinder,
        victim_type,
        rules,
    ) {
        // The victim's owner, ControlledByPlayer.
        if house_is_human_player(session, &*houses, victim_owner) {
            for event in [
                if vehicle {
                    "EVA_ReverseEngineeredVehicle"
                } else {
                    "EVA_ReverseEngineeredInfantry"
                },
                "EVA_NewTechnologyAcquired",
            ] {
                sounds.emit(SimSoundEvent::HouseEva {
                    owner: victim_owner,
                    event,
                });
            }
        }
        // RaiseEvent(0x50, grinder, -, false, victim), then 0x4F with
        // no source while the grinder still has a Tag.
        let follow_ups = &mut *call_follow_ups;
        follow_ups.tag(TagNote::object(grinder, 80, Some(grinder), Some(victim)));
        follow_ups.tag(TagNote::object(grinder, 79, Some(grinder), None));
    }
    if vehicle {
        call_follow_ups.push(CallFollowUp::HijackerRefund {
            vehicle: victim,
            grinder,
        });
    }
}

/// BuildingExt::ExtData::ReverseEngineer (Ares.dll 10012E00): only a
/// `ReverseEngineersVictims=` building reverse engineers, for its owner,
/// through HouseExt::ExtData::ReverseEngineer (10022360): a
/// `CanBeReversed=` victim records `ReversedAs=` (the victim's own type
/// when unset) unless the House lists it already. When the type was not
/// buildable before (PrereqValidate 10021B00, `can_build` with requirements
/// and queued counts) House+1FC is set when RequirementsMet (10021FF0),
/// asked after the record, answers at least Incomplete: a theater outside
/// `Prerequisite.RequiredTheaters` (Unbuildable) or an owned
/// `Prerequisite.Negative` entry (Forbidden) answer lower. Answers whether
/// the type was newly recorded.
fn ares_reverse_engineer(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    grinder: u64,
    victim_type: &ObjectType,
    rules: &RuleSet,
) -> bool {
    let Some(building) = entities.get(grinder) else {
        return false;
    };
    let owner = building.owner();
    if !interner
        .object_type(building.type_ref(), rules)
        .is_some_and(|object| object.building_type_ext().reverse_engineers_victims())
    {
        return false;
    }
    ares_reverse_engineer_victim(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        owner,
        victim_type,
        rules,
    )
}

/// HouseExt::ExtData::ReverseEngineer (Ares.dll 10022360) for a victim type.
#[allow(clippy::too_many_arguments)]
fn ares_reverse_engineer_victim(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    owner: crate::sim::intern::InternedId,
    victim_type: &ObjectType,
    rules: &RuleSet,
) -> bool {
    let (can_be_reversed, reversed_as) = victim_type.techno_combat().reverse_engineering();
    if !can_be_reversed {
        return false;
    }
    let reversed = reversed_as.cloned().unwrap_or_else(|| TechnoTypeReference {
        category: victim_type.category,
        id: victim_type.id.clone(),
    });
    if houses
        .get(&owner)
        .is_none_or(|house| house.has_ares_reverse_engineered(reversed.category, &reversed.id))
    {
        return false;
    }
    let was_buildable = match rules.object_in_category(reversed.category, &reversed.id) {
        Some(object) => {
            crate::sim::production::can_build(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                &*houses,
                triggers,
                ext_modules,
                rules,
                owner,
                object,
                false,
                true,
            ) == crate::sim::production::CanBuild::Yes
        }
        None => false,
    };
    let Some(house) = houses.get_mut(&owner) else {
        return false;
    };
    house.record_ares_reverse_engineered(&reversed);
    // 10022360 tests `RequirementsMet(type) >= 2` before House+1FC.
    let recheck = !was_buildable
        && rules
            .object_in_category(reversed.category, &reversed.id)
            .is_none_or(|object| {
                crate::sim::production::requirements_met(
                    entities,
                    interner,
                    type_tech_levels,
                    session,
                    debug_tools,
                    &*houses,
                    rules,
                    owner,
                    &houses[&owner],
                    object,
                ) >= crate::sim::production::RequirementStatus::Incomplete
            });
    if recheck && let Some(house) = houses.get_mut(&owner) {
        house.request_tech_recheck();
    }
    true
}

/// Phobos warhead `ReverseEngineer`: calls Ares HouseExt::ReverseEngineer
/// for the firing house with the victim's type, except for a
/// `MultiplayPassive` house.
#[allow(clippy::too_many_arguments)]
pub(crate) fn warhead_reverse_engineer(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    owner: crate::sim::intern::InternedId,
    target_type: crate::sim::intern::InternedId,
    rules: &RuleSet,
) -> bool {
    if houses
        .get(&owner)
        .is_none_or(|house| house.multiplay_passive())
    {
        return false;
    }
    let Some(victim_type) = interner.object_type(target_type, rules) else {
        return false;
    };
    ares_reverse_engineer_victim(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        owner,
        victim_type,
        rules,
    )
}

/// UnitClass_UpdatePosition_EnteredGrinder's hijacker refund (#368): a
/// vehicle whose captor InfantryType index (Techno `+0x338`) is not
/// negative credits the grinder's owner that type's refund to the
/// vehicle's owner (`GetRefund(owner, 0)`).
pub(crate) fn refund_ground_hijacker(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &mut Houses,
    vehicle: u64,
    grinder: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(vehicle) else {
        return;
    };
    let captor = entity.seldom.capture_infantry_type_index.get();
    let owner = entity.owner();
    if captor < 0 {
        return;
    }
    let Some(hijacker) = rules.type_array_at(ObjectCategory::Infantry, captor) else {
        return;
    };
    let (Some(house), Some(factors)) = (
        houses.get(&owner),
        houses
            .get(&owner)
            .map(|house| house.cost_factors_for(hijacker)),
    ) else {
        return;
    };
    let refund = crate::sim::production::type_refund(
        rules,
        hijacker,
        house,
        &factors,
        session.rule_policy(),
        false,
    );
    if let Some(receiver) = entities.get(grinder).map(|b| b.owner()) {
        crate::sim::credit_income::add_credits(&mut *houses, receiver, refund);
    }
}
