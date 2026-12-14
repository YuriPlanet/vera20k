//! Complete mutations of factory-held Techno identity and its accounting.
//!
//! The registry owns queue/charge kernels. This world-facing owner completes
//! their constructor, disposal and successor work before an operation returns.
//! Native StartProduction/AbandonProduction/StartNextQueued:
//! 0x004C9C70 / 0x004C9FF0 / 0x004CA5A0.
//! Delivery selection and placement keep their existing phase positions and
//! call settlement only after their successful world effects have committed.

use super::CancelOutcome;
use super::can_build::{check_build_limit, find_factory};
use super::factory::{
    AbandonedObject, EnqueueOutcome, FactoryHolder, held_time_to_build,
    held_time_to_build_with_speed, object_time_to_build_with_speed,
};
use super::production_tech::{factory_category_for_building, production_category_for_object};
use super::production_types::ProductionCategory;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::cheats::debug_flags_for;
use crate::sim::cheats::trainer_owner;
use crate::sim::command::CommandRefusal;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::movement::ground_pose::Position;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::encode_selected_production_record;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::raise_factory_building_limbo;
use crate::sim::world::{SimSoundEvent, Simulation};

/// An admitted HouseAbandon4FAA10 keeps this registry identity through
/// settlement/removal. This temporary value owns no Factory state. Native
/// Sidebar6ABAD0 can settle the product before the House cursor prefix;
/// direct FactoryAbandon/revalidation does not enter these local boundaries.
/// Source: tools/sidebar_oracle/cameo_order.md, executed linked/unlinked order.
struct HouseFactoryAbandonment {
    owner: InternedId,
    category: ProductionCategory,
    construction_order: u64,
    held_building: Option<u64>,
}

impl HouseFactoryAbandonment {
    fn capture(
        entities: &EntityStore,
        production: &ProductionState,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<Self> {
        let factory = production.factories().view(owner, category)?;
        Some(Self {
            owner,
            category,
            construction_order: factory.construction_order(),
            // StripAbandon6ABB69..6ABBB6 reads the actual held object's
            // RTTI before abandonment can destroy it, then clears734270.
            held_building: factory.object.and_then(|object| object.entity_id).filter(
                |&stable_id| {
                    entities
                        .get(stable_id)
                        .is_some_and(|entity| entity.category() == EntityCategory::Structure)
                },
            ),
        })
    }

    fn begin(
        &self,
        session: &ScenarioSession,
        lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    ) {
        if session.current_house() == Some(self.owner) {
            lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionFactoryAbandoning {
                    owner: self.owner,
                    category: self.category,
                    construction_order: self.construction_order,
                    held_building: self.held_building,
                },
            );
        }
    }

    fn finish(
        self,
        session: &ScenarioSession,
        lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    ) {
        Self::emit_unlinked(
            self.owner,
            self.category,
            self.construction_order,
            session,
            lifecycle_outputs,
        );
    }

    fn emit_unlinked(
        owner: InternedId,
        category: ProductionCategory,
        construction_order: u64,
        session: &ScenarioSession,
        lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    ) {
        if session.current_house() == Some(owner) {
            lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionFactoryUnlinked {
                    owner,
                    category,
                    construction_order,
                },
            );
        }
    }
}

/// The PRODUCE event for `type_id`: `HouseClass::Begin_Production @ 0x004FA350`.
///
/// The build needs an online factory that may build it, `FindFactory(0,1,1)`
/// (`0x004FA438`), whose `CanBuild(type, 1, 1)` asks only the build limit and
/// lets a type at it through while one of the house's factories holds it
/// (`0x004F8348`); a PRODUCE event asks no second time (`0x004C7130` passes
/// 0). Nothing here asks the house's prerequisites: the sidebar offers only
/// what the strip keeps; the late House recheck sends cancellation events
/// for options it drops ([`recalculate_strips`]). A stopped active object of the same
/// type takes the same-type branch (`0x004FA5A8..0x004FA5C4`): a held build
/// resumes, and a finished one stays (the build start refuses stage 54,
/// `0x004C9ECD`). Otherwise `FactoryClass::StartProduction @ 0x004C9C70`
/// starts or queues the build. Resume checks the next charge only after
/// unpausing/rearming; House ignores its AL, so a short wallet still admits
/// the request and stalls at the next due step. A queue already holding `[General]
/// MaximumQueuedObjects=` builds, or a type at its limit
/// (`HouseClass::CheckBuildLimit`, `0x004C9CEA`), refuses the append and
/// scolds the local player.
///
/// StartNext4CA60A passes force1. Failed FindFactory(0,1,1) then permits
/// (1,0,1) at4FA45B, still rejecting Selling/InLimbo before construction.
/// Only that fallback requests a held start from the shared Resume owner;
/// the ordinary online path and Building factories pass false.
///
/// A building PRODUCE names its type's RTTI (BuildingType 7,
/// `AddCameo(7, ..)` at `0x00445762`), which Begin_Production refuses without
/// a scold while that category's factory runs: rate (+0x38) set and +0x70
/// clear (`0x004FA520..0x004FA550`). Otherwise, unless it resumes the same
/// type, StartProduction first abandons whatever the factory holds, held or
/// finished (`0x004C9C7F..0x004C9C89`, AbandonProduction `0x004C9FF0`:
/// [`settle_abandoned`]), and a BuildingType always takes the create path
/// (`0x004C9C95..0x004C9C98`). The sidebar refuses a busy structure strip, so
/// only a building PRODUCE sent before an earlier one executed reaches either
/// branch. `[General] BuildingProductionQueue=yes` (Phobos' key, which VERA's
/// Building Production Queue option also sets through the scenario's rules)
/// skips both the busy refusal (`0x4FA520`) and the held-product abandon
/// (`0x4C9C7B`), so the PRODUCE appends to the factory queue instead.
///
/// A refusal says why (VERA, for a module's `OrderRefused`; the native
/// receiver refuses silently): no factory is `Prerequisite`, the busy
/// building factory and a refused append `QueueFull`, a module's
/// `ProductionQueued` refusal `Vetoed`.
///
/// For tests: the PRODUCE executor resolves the selection
/// ([`production_selection`]) and enqueues it ([`enqueue_selected`]) itself.
#[cfg(any(test, feature = "test-support"))]
pub fn enqueue_by_type<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    type_id: impl Into<InternKey<'k>>,
    effects: &mut FrameEffects<'_>,
    force: bool,
) -> Result<(), CommandRefusal> {
    let selection = production_selection(&sim.interner, rules, type_id)?;
    enqueue_selected(sim, rules, owner, selection, effects, force)
}

/// The PRODUCE event's type as a production selection; `Other` for a type
/// with none.
pub(crate) fn production_selection<'k>(
    interner: &StringInterner,
    rules: &RuleSet,
    type_id: impl Into<InternKey<'k>>,
) -> Result<super::ProductionSelection, CommandRefusal> {
    interner
        .key_object_type(type_id.into(), rules)
        .and_then(|object| super::ProductionSelection::for_type(rules, object))
        .ok_or(CommandRefusal::Other)
}

/// Shared BeginProduction4FA350 body. The native selector is independent
/// of the type's Naval flag; only exact RTTI7 has the busy-building refusal
/// at4FA52E. Semantic callers supply that type's ordinary cameo selector.
pub(crate) fn enqueue_selected<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    selection: super::ProductionSelection,
    effects: &mut FrameEffects<'_>,
    force: bool,
) -> Result<(), CommandRefusal> {
    let owner = owner.into();
    if !super::trace::enabled() {
        return enqueue_selected_inner(sim, rules, owner, selection, effects, force);
    }
    // Do not intern anything for a diagnostic. Normal live owners are already
    // interned; an unresolved owner is not attributed to a house in this trace.
    let owner_id = sim.interner.key_id(owner);
    let category = selection.category(rules);
    let requested = selection.object_type(rules).map(|ty| ty.id.as_str());
    let before = owner_id.zip(category).map_or(serde_json::Value::Null,
        |(id, c)| super::trace::holder(sim, id, c));
    let outcome = enqueue_selected_inner(sim, rules, owner, selection, effects, force);
    if let Some(id) = owner_id {
        super::trace::native(sim, id, "begin", requested, category, force, before, &outcome);
    }
    outcome
}

fn enqueue_selected_inner<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternKey<'k>,
    selection: super::ProductionSelection,
    effects: &mut FrameEffects<'_>,
    force: bool,
) -> Result<(), CommandRefusal> {
    let Some(obj) = selection.object_type(rules) else {
        return Err(CommandRefusal::Other);
    };
    let Some(category) = selection.category(rules) else {
        return Err(CommandRefusal::Other);
    };
    let type_id = obj.id.as_str();
    let owner_id = sim.interner.intern_key(owner);
    // HouseBegin4FA41C clears the local prediction gate before FindFactory
    // can refuse. This fact leaves the cameo request itself with its strip
    // owner. Native: tools/sidebar_oracle/pending_production.md.
    if sim.session.current_house() == Some(owner_id) {
        sim.lifecycle_outputs.emit(
            crate::sim::world::LifecycleOutput::ProductionBeginAttempted {
                owner: owner_id,
                category,
                naval: selection.naval,
            },
        );
    }
    let held_start = if find_factory(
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
        owner_id,
        obj,
        false,
        true,
        true,
    )
    .is_some()
    {
        false
    } else if force
        && find_factory(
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
            owner_id,
            obj,
            true,
            false,
            true,
        )
        .is_some()
    {
        // House4FA45B's forced fallback alone supplies Resume(1).
        true
    } else {
        return Err(CommandRefusal::Prerequisite);
    };
    let type_interned = sim.interner.intern(type_id);
    let building = obj.category == ObjectCategory::Building;
    let building_production_queue = rules.general.building_production_queue;
    // Phobos `HouseClass_BeginProduction_SkipBuilding 0x4FA520`.
    if selection.rtti == 7
        && !building_production_queue
        && sim
            .production
            .factories()
            .view(owner_id, category)
            .is_some_and(|factory| factory.is_running())
    {
        return Err(CommandRefusal::QueueFull);
    }
    if let Some((active, suspended)) = sim.production.factories().active_object(owner_id, category)
        && active == type_interned
        && suspended
    {
        //4FA5A8/+70 bypasses construction even at stage54. Resume4C9EA0
        // then refuses a complete product, but House ignores its AL and
        // still links/returns0. Source: factory_hold_resume.md.
        let time_to_build = sim
            .production
            .factories()
            .view(owner_id, category)
            .and_then(|factory| factory.object)
            .map_or(0, |held| {
                held_time_to_build(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    &sim.power_states,
                    sim.production.live_rules(),
                    rules,
                    held,
                )
            });
        let frame = sim.session.binary_frame();
        let money = crate::sim::credit_income::available_money(&sim.houses, owner_id);
        sim.production.edit_factories().resume(
            FactoryHolder::House(owner_id, category),
            time_to_build,
            frame,
            held_start,
            money,
        );
        publish_cameo_factory_link(
            &sim.production,
            &sim.session,
            &mut sim.lifecycle_outputs,
            owner_id,
            category,
            type_interned,
        );
        return Ok(());
    }
    // VERA: a Wasm module `ProductionQueued` decision may refuse a PRODUCE
    // before StartProduction (RFC 0001 6f, `sim::ext_modules::decide`);
    // StartNext's reissue (`force`) is already queued.
    if !force
        && crate::sim::ext_modules::production_queued_ask(
            &sim.trigger_runtime,
            &sim.houses,
            rules,
            owner_id,
            obj,
        )
        .is_some_and(|ask| sim.decide(rules, ask).refuses())
    {
        return Err(CommandRefusal::Vetoed);
    }
    let holder = FactoryHolder::House(owner_id, category);
    // Phobos `FactoryClass_QueueProduction_ForceCheckBuilding 0x4C9C7B`:
    // with the queue enabled a building PRODUCE appends behind the held
    // product instead of abandoning it.
    if building
        && !building_production_queue
        && let Some(abandoned) = sim.production.factories().pending_abandonment(holder)
    {
        settle_abandoned(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &mut sim.production,
            &sim.session,
            &mut sim.houses,
            rules,
            owner_id,
            holder,
            abandoned,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    let cost = cost_of(&sim.interner, &sim.houses, owner_id, obj, rules);
    let at_build_limit = check_build_limit(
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
        owner_id,
        obj,
    );
    let outcome = sim.production.enqueue(
        owner_id,
        category,
        type_interned,
        cost,
        rules.general.maximum_queued_objects,
        at_build_limit,
        force,
    );
    if outcome == EnqueueOutcome::AppendRefused {
        sim.sound_events
            .emit(SimSoundEvent::ProductionRefused { owner: owner_id });
        // The append is refused — the queue is at `[General]
        // MaximumQueuedObjects=` or the type is at its build limit — and the
        // caller already wrote the cameo's request record for the press.
        // Leaving that record set draws a clock that never finishes and never
        // clears. Native clears the request on the refused PRODUCE, and the
        // client turns this into the same clear.
        //
        // The arms that refuse before the queue — no factory, a busy building
        // line — deliberately do not clear: a brain asking for what it cannot
        // build yet is a caller bug, and `ControlBoard`'s gate keeps it from
        // reaching this function at all.
        effects.clear_production_request(
            super::production_types::BuildTypeId::new(type_interned, obj.category),
        );
        return Err(CommandRefusal::QueueFull);
    }
    if outcome == EnqueueOutcome::Started {
        start_active_production(
            sim,
            rules,
            FactoryHolder::House(owner_id, category),
            type_interned,
            effects,
            held_start,
        )
        .expect("validated StartProduction type must construct one Techno");
    }
    Ok(())
}

/// The SUSPEND event: `HouseClass::Suspend_Production @ 0x004FA910` puts the
/// category's running build on hold.
pub fn suspend_production<'k>(
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    owner: impl Into<InternKey<'k>>,
    category: ProductionCategory,
) -> bool {
    let Some(owner_id) = interner.key_id(owner.into()) else {
        return false;
    };
    let frame = session.binary_frame();
    production
        .edit_factories()
        .suspend(owner_id, category, frame, true)
}

/// Start the build an active factory head holds. `HouseClass::Begin_Production
/// @ 0x004FA350` runs `FactoryClass::StartProduction @ 0x004C9C70`, which calls
/// `type->CreateInstance(owner)` and stores the result at `Factory+0x58`, then
/// the build start `FactoryClass::ResumeProduction @ 0x004C9EA0` at
/// `0x004FA628`, which arms the step rate and timer from that object's
/// `Time_To_Build`. Queued tail entries start only when
/// `FactoryClass::StartNextQueued @ 0x004CA5A0` promotes them, which runs the
/// same Begin_Production (`0x004CA60A`).
///
/// With initialized queues and successful allocations, Begin_Production's
/// network headstart (`0x004FA631..0x004FA68F`) is skipped:
/// it needs the factory unsuspended just before the start (read at
/// `0x004FA622`), and every path there has just suspended it (StartProduction's
/// create path, `0x004C9D72`) or resumed a suspended one (`0x004FA5A8..0x004FA5C6`).
/// A queue append (`0x004C9D22..0x004C9D2E`) returns at `0x004FA612` first, and
/// a promotion's StartProduction never appends (`0x004C9CC9..0x004C9CCF`).
/// A returning first-append allocation failure can instead keep the count at
/// zero and reach that branch (`0x004C9D20..0x004C9D31`); its allocator/prediction
/// history remains unproven and is not modeled here.
///
/// A computer's building factory runs the same StartProduction and build
/// start (`BuildingClass::Factory_AI`, `0x0045039A` and `0x004503C5`).
/// StartProduction also marks a computer house's building
/// (`+0x6CA = 1`, `0x004C9DC5`), the `[Structures]` AI Rebuildable byte
/// (`0x0044FB61`), which only the map writer and the building's CRC read;
/// VERA does not keep it.
pub(super) fn start_active_production(
    sim: &mut Simulation,
    rules: &RuleSet,
    holder: FactoryHolder,
    type_id: InternedId,
    effects: &mut FrameEffects<'_>,
    held_start: bool,
) -> Option<u64> {
    let (owner_id, category) = sim
        .production
        .factories()
        .factory(holder)
        .map(|factory| (factory.owner(), factory.category()))?;
    let obj = sim
        .interner
        .object_type_in_category(type_id, category.object_category(), rules)?;
    // A factory-held object is still in limbo and has no cell authority. Zero
    // is only inert storage here; the result-bearing Unlimbo later installs the
    // selected delivery/placement coordinate on this same stable identity.
    let stable_id =
        sim.construct_resolved_object_limbo_at_height(obj, owner_id, 0, 0, 0, 0, rules, effects)?;
    // FactoryClass::StartProduction4C9DD3..4C9DED (gamemd): quote the actual
    // constructed Techno's owner once for both debt and its retained +300.
    // Resume and queue append never construct here or replace this quote.
    let product_owner = sim.substrate.entities.get(stable_id)?.owner();
    let start_price = cost_of(&sim.interner, &sim.houses, product_owner, obj, rules);
    let linked = sim
        .production
        .edit_factories()
        .link_active_entity(holder, stable_id, start_price);
    if linked != Some(stable_id) {
        let _ = sim.discard_constructed_limbo(stable_id, rules, effects);
        return None;
    }
    sim.substrate
        .entities
        .get_mut(stable_id)?
        .record_production_start_price(start_price);
    let single_factory_speed = matches!(holder, FactoryHolder::PlayerBuilding(..));
    let time_to_build = object_time_to_build_with_speed(
        &sim.interner,
        &sim.houses,
        &sim.power_states,
        sim.production.live_rules(),
        rules,
        owner_id,
        obj,
        single_factory_speed,
    );
    let frame = sim.session.binary_frame();
    let money = crate::sim::credit_income::available_money(&sim.houses, owner_id);
    sim.production
        .edit_factories()
        .resume(holder, time_to_build, frame, held_start, money);
    if let FactoryHolder::House(owner, category) = holder {
        publish_cameo_factory_link(
            &sim.production,
            &sim.session,
            &mut sim.lifecycle_outputs,
            owner,
            category,
            type_id,
        );
    }
    Some(stable_id)
}

/// Transport the original reached local4FA6AA link to its app-owned strip.
/// Queued/refused StartProduction never constructs here; same-type resume
/// explicitly publishes the same link. Registry identity stays authoritative.
fn publish_cameo_factory_link(
    production: &ProductionState,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
) {
    if session.current_house() != Some(owner) {
        return;
    }
    if let Some(factory) = production.factories().view(owner, category) {
        lifecycle_outputs.emit(
            crate::sim::world::LifecycleOutput::ProductionFactoryLinked {
                owner,
                type_id,
                category,
                construction_order: factory.construction_order(),
            },
        );
    }
}

/// Finish `FactoryClass::AbandonProduction @ 0x004C9FF0` for an object the registry
/// let go: refund it ([`refund_abandoned`]); a house no human controls then
/// forgets its choice of that kind (`0x004CA082..0x004CA0DD`: the building
/// choice of `sim::ai_base_building`, or a choice of `sim::ai_unit_choice`);
/// then the held limbo object's destruction without rewinding RNG and the
/// factory's held=NULL (`0x004CA0E0..0x004CA109`), which it leaves for the
/// world caller as its last act ([`crate::sim::world::CallFollowUp::AbandonTail`]).
pub(crate) fn settle_abandoned(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    houses: &mut Houses,
    rules: &RuleSet,
    owner_id: InternedId,
    holder: FactoryHolder,
    abandoned: AbandonedObject,
) {
    // NPSE 2.0 AbandonProduction C2EFB4..C2F06D releases the held
    // object's House before refund, even for human factories or while the
    // switch is off. Later choice cleanup keeps the Factory's own House.
    if rules.npatch()
        && let Some((owner, category, naval)) = abandoned.entity_id.and_then(|id| {
            let entity = entities.get(id)?;
            let ty = entity_object_type(interner, entity, rules)?;
            Some((entity.owner(), ty.category, ty.naval))
        })
        && let Some(house) = houses.get_mut(&owner)
    {
        house.ai_production_mut().release_parallel(category, naval);
    }
    let category = production
        .factories()
        .factory(holder)
        .map(|factory| factory.category());
    if let Some(category) = category {
        refund_abandoned(
            entities,
            interner,
            &mut *houses,
            rules,
            owner_id,
            category,
            &abandoned,
        );
    }
    clear_abandoned_parallel_factory(
        interner,
        &mut *houses,
        rules,
        holder,
        owner_id,
        abandoned.type_id,
    );
    let category = category.map(ProductionCategory::object_category);
    // NPSE 2.0 AbandonProduction C33B50..C33B79 reads product Naval.
    let naval = interner
        .object_type(abandoned.type_id, rules)
        .is_some_and(|ty| ty.naval);
    production
        .edit_factories()
        .reset_for_abandon(holder, session.binary_frame());
    if let Some(category) = category
        && let Some(house) = houses.get_mut(&owner_id)
        && !house.is_controlled_by_human(session.rule_policy())
    {
        match UnitChoiceKind::of(category, naval, rules.npatch()) {
            Some(kind) => house.ai_unit_choices_mut().clear(kind),
            None => {
                house.prune_ai_building_queue();
                house
                    .ai_production_mut()
                    .advance_building_choice(rules.general.building_production_queue);
            }
        }
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::AbandonTail {
        holder,
        entity: abandoned.entity_id,
    });
}

/// `HouseClass::AI_Manage_Build_Queue`'s factory loop (`0x004FE04F..
/// 0x004FE098`): from the last factory in FactoryClass::Array to the first,
/// each that house `owner` owns (`+0x6C`) is held (`Suspend(1) @
/// 0x004C9E60`, whose writes the delete drops), abandoned and deleted
/// ([`abandon_production`]; the destructor's own AbandonProduction finds no
/// object left). Each pass settles and deletes before the next reads its
/// factory: discarding a product that is itself a factory building runs its
/// Limbo's queue callback (`0x00445DF4..0x00445E14`, also on the
/// already-limbo branch `0x004458CE`), which can abandon a later factory's
/// object.
pub(crate) fn abandon_house_factories(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    for holder in sim.production.factories().owner_holders_last_first(owner) {
        abandon_production(
            &mut sim.substrate.call_follow_ups,
            &sim.production,
            holder,
            owner,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
}

/// VERA (RFC 0001 6j): house `owner`'s own queues (`FactoryHolder::House`)
/// whose product its VERA AI commander did not order are abandoned and
/// deleted, as [`abandon_house_factories`] does: each product is refunded as
/// a cancel refunds it and the builds queued behind it go. A queue led by a
/// product the commander ordered stays, with whatever waits behind it. A bot
/// that stopped leaves its builds there; the commander delivers only what it
/// ordered (`PendingObject::commander_order`), so it would wait behind them,
/// and any other native AI builds at its own factory buildings and would
/// leave their cost tied up in them. Returns whether a queue went.
pub fn abandon_uncommanded_house_queues(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let factories = sim.production.factories();
    let holders: Vec<FactoryHolder> = factories
        .owner_holders_last_first(owner)
        .into_iter()
        .filter(|&holder| {
            matches!(holder, FactoryHolder::House(..))
                && factories
                    .factory(holder)
                    .is_some_and(|factory| !factory.object().is_some_and(|o| o.commander_order))
        })
        .collect();
    for &holder in &holders {
        abandon_production(
            &mut sim.substrate.call_follow_ups,
            &sim.production,
            holder,
            owner,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    !holders.is_empty()
}

/// `FactoryClass::AbandonProduction @ 0x004C9FF0` and the delete (`vt+0x20`)
/// of `holder`'s factory, whose house (`+0x6C`) is `owner`: the object it
/// holds is settled ([`settle_abandoned`]), then the factory is deleted, as
/// the caller's last acts: left for it
/// ([`crate::sim::world::CallFollowUp::SettleAbandoned`],
/// [`crate::sim::world::CallFollowUp::DeleteFactory`]), which makes them
/// when its call returns.
pub(super) fn abandon_production(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    holder: FactoryHolder,
    owner: InternedId,
) {
    if let Some(abandoned) = production.factories().pending_abandonment(holder) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::SettleAbandoned {
            owner,
            holder,
            abandoned,
        });
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::DeleteFactory { holder });
}

/// `FactoryClass_AbandonProduction` at `0x4CA07A`, after the refund: the
/// house's category pointer is nulled without checking which factory
/// abandoned the object. Ares (`10024EE0`) does so for any factory and
/// product, Phobos for a building's factory and a forbidden category or
/// product.
fn clear_abandoned_parallel_factory(
    interner: &StringInterner,
    houses: &mut Houses,
    rules: &RuleSet,
    holder: FactoryHolder,
    owner: InternedId,
    type_id: InternedId,
) {
    let serial = rules.serial_ai_queues_act();
    if !serial && !(matches!(holder, FactoryHolder::Building(_)) && rules.parallel_ai_queues_act())
    {
        return;
    }
    let product = interner.object_type(type_id, rules).map(|object| {
        (
            object.category,
            object.naval,
            object.forbid_parallel_ai_queues,
        )
    });
    let Some((category, naval, forbidden)) = product else {
        return;
    };
    if !serial && !forbidden && !rules.parallel_ai_queues().forbids_category(category, naval) {
        return;
    }
    let slot = crate::sim::ai_base_building::AiFactorySlot::for_product(category, naval);
    if let Some(house) = houses.get_mut(&owner) {
        house.ai_production_mut().set_parallel_factory(slot, None);
    }
}

/// The AbandonProduction refund: the object's Cost_Of for its owner now, less the
/// Balance it still owed (`0x004CA029..0x004CA043`), through `HouseClass::Add_Credits
/// @ 0x004F9950` (`0x004CA046`). A FactoryPlant gained or lost during the build
/// changes that Cost_Of, so the refund can differ from what was paid, negative
/// included.
fn refund_abandoned(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    rules: &RuleSet,
    owner_id: InternedId,
    category: ProductionCategory,
    abandoned: &AbandonedObject,
) {
    // FactoryClass::AbandonProduction4CA02E values the concrete held Techno
    // for its current owner;4CA040 still credits the Factory owner. Keep the
    // factory's concrete type family for identity-free registry fixtures.
    let (cost_owner, object) = abandoned
        .entity_id
        .and_then(|id| entities.get(id))
        .map_or_else(
            || {
                (
                    owner_id,
                    interner.object_type_in_category(
                        abandoned.type_id,
                        category.object_category(),
                        rules,
                    ),
                )
            },
            |entity| (entity.owner(), entity_object_type(interner, entity, rules)),
        );
    let Some(object) = object else {
        return;
    };
    let refund =
        cost_of(interner, &*houses, cost_owner, object, rules).wrapping_sub(abandoned.balance);
    crate::sim::credit_income::add_credits(&mut *houses, owner_id, refund);
}

/// Native HouseAbandon selects either an indexed type or the wildcard -1
/// active slot used by mobile PLACE. This request is ephemeral; the registry
/// remains the sole owner of the held object, queue and Factory lifetime.
#[derive(Debug, Clone, Copy)]
pub enum ProductionCancellation<'a> {
    Type { type_id: InternKey<'a>, naval: bool },
    Category(ProductionCategory),
    Selected(super::ProductionSelection),
}

/// Test composite for [`cancel_production_notes`] + `apply_call_follow_ups`
/// (production DRAINs: `apply_production_record`, `apply_command_with_overlays`,
/// `place_production_with_overlays`, `release_delivered_mobile`,
/// `recheck_commander_orders`, `exit_finished_object`, and building detach).
#[cfg(any(test, feature = "test-support"))]
pub fn cancel_production_for_owner<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    request: ProductionCancellation<'_>,
    all: bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let cancelled = cancel_production_notes(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &mut sim.interner,
        &mut sim.production,
        &sim.session,
        &mut sim.lifecycle_outputs,
        &mut sim.houses,
        rules,
        owner,
        request,
        all,
    );
    if cancelled {
        sim.apply_call_follow_ups(rules, effects);
    }
    cancelled
}

/// HouseAbandon4FAA10 for ABANDON/ALL, BuildingDetach and successful or
/// failed PLACE. The indexed branch prefers a matching queued copy for
/// BuildCat0; wildcard -1 admits NULL-held cleanup after Completed. One
/// owner publishes the local prefix, settles and leaves any abandon tail,
/// unlinked output and next-queued start as [`CallFollowUp`] notes for the
/// world caller to drain.
pub(in crate::sim) fn cancel_production_notes<'k>(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    request: ProductionCancellation<'_>,
    all: bool,
) -> bool {
    let request = match request {
        ProductionCancellation::Type { type_id, naval } => {
            let Some(object) = interner.key_object_type(type_id, rules) else {
                return false;
            };
            let Some(mut selection) = super::ProductionSelection::for_type(rules, object) else {
                return false;
            };
            // Keep this name-only adapter's independent Naval argument.
            // Typed native callers retain their RTTI/index through Selected.
            selection.naval = naval;
            ProductionCancellation::Selected(selection)
        }
        request => request,
    };
    let (category, type_id, build_cat) = match request {
        ProductionCancellation::Selected(selection) => {
            let Some(category) = selection.category(rules) else {
                return false;
            };
            //4FAB3D compares exactly -1. Other negative values do not match
            // any registered type and are not wildcard cancellation.
            if selection.type_index == -1 {
                (category, None, None)
            } else {
                let Some(object) = selection.object_type(rules) else {
                    return false;
                };
                (
                    category,
                    Some(interner.intern(&object.id)),
                    object
                        .build_cat
                        .filter(|_| object.category == ObjectCategory::Building),
                )
            }
        }
        ProductionCancellation::Type { .. } => unreachable!("normalized the type selector above"),
        ProductionCancellation::Category(category) => (category, None, None),
    };
    let owner_id = interner.intern_key(owner.into());
    let abandonment = HouseFactoryAbandonment::capture(entities, production, owner_id, category);
    let structure_abandon = rules.phobos() || rules.general.building_production_queue;
    let outcome = production.edit_factories().cancel_one(
        owner_id,
        category,
        type_id,
        all,
        build_cat,
        structure_abandon,
    );
    match outcome {
        CancelOutcome::NoMatch => false,
        CancelOutcome::QueuedRemoved => true,
        CancelOutcome::AdmittedEmpty => {
            let abandonment = abandonment.expect("admitted House abandon has a Factory");
            abandonment.begin(session, lifecycle_outputs);
            abandonment.finish(session, lifecycle_outputs);
            finish_house_abandon(
                call_follow_ups,
                interner,
                production,
                rules,
                owner_id,
                category,
            );
            true
        }
        CancelOutcome::AbandonedActive(object) => {
            let abandonment = abandonment.expect("admitted House abandon has a Factory");
            abandonment.begin(session, lifecycle_outputs);
            settle_abandoned(
                entities,
                call_follow_ups,
                interner,
                production,
                session,
                houses,
                rules,
                owner_id,
                FactoryHolder::House(owner_id, category),
                object,
            );
            call_follow_ups.push(crate::sim::world::CallFollowUp::FinishHouseAbandon {
                owner: owner_id,
                category,
                construction_order: abandonment.construction_order,
            });
            true
        }
    }
}

/// Apply [`crate::sim::world::CallFollowUp::FinishHouseAbandon`] after
/// `AbandonTail` destroyed any held limbo object: emit the local unlink
/// notice and either start the next queued build or delete the empty factory.
pub(crate) fn finish_house_abandon_note(
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    construction_order: u64,
) {
    HouseFactoryAbandonment::emit_unlinked(
        owner,
        category,
        construction_order,
        session,
        lifecycle_outputs,
    );
    finish_house_abandon(
        call_follow_ups,
        interner,
        production,
        rules,
        owner,
        category,
    );
}

/// Apply [`crate::sim::world::CallFollowUp::UpdateFactoryQueueTail`] after
/// `AbandonTail` settled an unbuildable active product: start the next queued
/// build and leave [`crate::sim::world::CallFollowUp::DeleteEmptyFactory`]
/// behind it.
pub(crate) fn finish_factory_queue_abandon(
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    production: &mut ProductionState,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
) {
    start_next_queued(
        call_follow_ups,
        interner,
        production,
        rules,
        owner,
        category,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::DeleteEmptyFactory { owner, category });
}

/// HouseAbandon4FABAB samples the queue before StartNext. A nonempty queue
/// enters4FAC96 and retains Factory even if forced Begin rejects its last
/// entry;509140's later empty check owns that deletion. An empty queue
/// clears the House slot/deletes Factory at4FAC21/4FAC2D instead.
fn finish_house_abandon(
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    production: &mut ProductionState,
    rules: &RuleSet,
    owner_id: InternedId,
    category: ProductionCategory,
) {
    let queued = production
        .factories()
        .view(owner_id, category)
        .is_some_and(|factory| !factory.queue.is_empty());
    if queued {
        start_next_queued(
            call_follow_ups,
            interner,
            production,
            rules,
            owner_id,
            category,
        );
    } else {
        production.delete_factory(FactoryHolder::House(owner_id, category));
    }
}

/// FactoryStartNext4CA5A0 pops exactly one type, then calls the single
/// HouseBeginProduction port with force1 (4CA60A), which it leaves for the
/// world caller as its last act, unread
/// ([`crate::sim::world::CallFollowUp::BeginProduction`]). FindFactory
/// admission precedes StartProduction and the constructor/RNG/identity
/// allocation.
pub(super) fn start_next_queued(
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    production: &mut ProductionState,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
) {
    if let Some(type_id) = production
        .edit_factories()
        .start_next_queued(owner, category)
    {
        //4CA5EE..4CA60A reissues the popped type's own RTTI/index/Naval.
        if let Some(object) =
            interner.object_type_in_category(type_id, category.object_category(), rules)
            && let Some(selection) = super::ProductionSelection::for_type(rules, object)
        {
            call_follow_ups
                .push(crate::sim::world::CallFollowUp::BeginProduction { owner, selection });
        }
    }
}

#[cfg(test)]
pub(super) fn active_entity_id(
    entities: &EntityStore,
    production: &ProductionState,
    owner_id: InternedId,
    category: ProductionCategory,
) -> Option<u64> {
    production
        .factories()
        .view(owner_id, category)
        .and_then(|view| view.object.and_then(|object| object.entity_id))
        .filter(|&stable_id| entities.contains(stable_id))
}

/// Delivery effects already committed; retain the revealed identity and let
/// the original Abandon selector settle the Factory and any successor.
/// A refused vehicle delivery must never call this operation.
pub(in crate::sim) fn release_delivered_mobile(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    cancellation: ProductionCancellation<'_>,
    effects: &mut FrameEffects<'_>,
) {
    let product = sim
        .production
        .factories()
        .view(owner, category)
        .and_then(|factory| factory.object)
        .map(|object| {
            object
                .entity_id
                .expect("a factory product owns its constructed identity")
        });
    sim.production.edit_factories().complete_production(
        owner,
        category,
        sim.session.binary_frame(),
    );
    if cancel_production_notes(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &mut sim.interner,
        &mut sim.production,
        &sim.session,
        &mut sim.lifecycle_outputs,
        &mut sim.houses,
        rules,
        owner,
        cancellation,
        false,
    ) {
        sim.apply_call_follow_ups(rules, effects);
    }
    // HousePlace4FB66D joins4FB4B4 after Abandon/StartNext, then records the
    // successfully delivered type at4FB4B7. Never score the promoted type.
    if let Some(product) = product {
        let object = BuiltObject::capture(&sim.substrate.entities, product);
        record_last_built(
            &sim.interner,
            &mut sim.sound_events,
            &mut sim.houses,
            rules,
            owner,
            object,
        );
        // Wasm module `Birth` (RFC 0001 appendix 4.3).
        sim.raise_module_event(rules, effects, ModuleEvent::birth(product, None));
    }
}

/// Temporary facts from one actual product. Live delivery captures at its
/// RecordLastBuilt boundary after promotion/exit. Walls retain ctor Location
/// through native UnInit5F65F0 until deferred delete725C70. Capture their
/// retained pending identity before that shared drain without moving accounting.
/// Type and Location always come from the same authoritative entity.
#[derive(Debug, Clone, Copy)]
pub(super) struct BuiltObject {
    type_id: InternedId,
    category: ObjectCategory,
    location: Position,
}

impl BuiltObject {
    pub(super) fn capture(entities: &EntityStore, product: u64) -> Self {
        let entity = entities.get(product).unwrap_or_else(|| {
            panic!("successfully produced object {product} must remain available for recording")
        });
        Self {
            type_id: entity.type_ref(),
            category: entity.category().into(),
            location: entity.position,
        }
    }
}

/// `HouseClass::Record_Last_Built @ 0x004FB6B0` for the object that left
/// its factory: `HouseClass::Place_Production` calls it
/// after a successful exit (`0x004FB4B7`: a player's placed building, a
/// delivered unit) and a computer's building factory after its placement
/// (`BuildingClass::Factory_AI`, `0x004501A4`). The object's kind counter
/// (`+0x55A0`, `+0x55B4`, `+0x55C8` or `+0x55DC`) grows unless its type is
/// `DontScore=` (`+0xC9F`);
/// [`MatchStatistics::built`](crate::sim::house_state::MatchStatistics) is
/// the sum of the four. Before DontScore, each class stores its own Type
/// ArrayIndex (+26C/+270/+274/+278): TEvent19..22 reads the most recent one,
/// even for an unscored product. Executed: tag_lifecycle --build-type-events.
/// Original4FB7CA..4FB7FF overrides the class cue with type CreateSound,
/// copies raw Location and requests Voc7509E0 with null handle. No local,
/// human, alive or limbo gate applies; DontScore only gates the counter.
/// Original4FB804 requests the existing House+1FC tech recheck afterward.
/// House+246 and its90-frame timer (4F8DD3..4F8E21) remain a separate
/// documented raw-save residual.
pub(super) fn record_last_built(
    interner: &StringInterner,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: BuiltObject,
) {
    let type_id = object.type_id;
    let Some(ty) = interner.object_type_in_category(type_id, object.category, rules) else {
        return;
    };
    let (category, scores) = (ty.category, !ty.dont_score);
    let sound = ty
        .create_sound()
        .or_else(|| match category {
            ObjectCategory::Vehicle => rules.general.create_unit_sound(),
            ObjectCategory::Infantry => rules.general.create_infantry_sound(),
            ObjectCategory::Aircraft => rules.general.create_aircraft_sound(),
            ObjectCategory::Building => None,
        })
        .map(|sound| rules.sound_name(sound));
    let type_index = interner
        .type_array_index(type_id, category, rules)
        .expect("a produced object belongs to its class Type registry");
    if let Some(house) = houses.get_mut(&owner) {
        house.record_built_type(category, type_index);
        if scores {
            house.record_scored_production(category, type_index);
        }
    }
    if let Some(sound) = sound {
        sound_events.emit(SimSoundEvent::voc_at(sound, &object.location));
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.request_tech_recheck();
    }
}

/// Matching identity captured by a successful placement admission. The caller
/// cannot combine an entity ID with another owner's type or factory category.
pub(super) struct ReadyFactoryObject {
    owner: InternedId,
    holder: FactoryHolder,
    entity_id: u64,
}

impl ReadyFactoryObject {
    pub(super) fn entity_id(&self) -> u64 {
        self.entity_id
    }

    /// Factory::CompletedProduction4CA1A0 precedes the placed object's radio C.
    pub(super) fn complete_placement(
        &self,
        production: &mut ProductionState,
        session: &ScenarioSession,
    ) {
        production
            .edit_factories()
            .complete_production_holder(self.holder, session.binary_frame());
    }

    /// VERA `PerFactoryQueues=yes`: the factory slot the placed building
    /// came from, which [`super::per_factory::promote_or_remove_holder`]
    /// frees in place of the House abandon below.
    pub(super) fn per_factory_holder(&self) -> Option<FactoryHolder> {
        matches!(self.holder, FactoryHolder::PlayerBuilding(..)).then_some(self.holder)
    }

    /// HousePlace4FB2C7 abandons only AFTER radio C4FB2AD. A consumed upgrade
    /// or wall still follows this tail; its pending object stays resolvable.
    /// The owner and request its caller passes to
    /// [`cancel_production_notes`]: HousePlace4FB2C7 retains its original
    /// nonnegative index, and HouseAbandon's shared BuildCat0/NULL-held
    /// admission decides retention, including a consumed wall whose entity
    /// has already expired.
    pub(super) fn abandon_after_placement(
        self,
        selection: super::ProductionSelection,
    ) -> (InternedId, ProductionCancellation<'static>) {
        (self.owner, ProductionCancellation::Selected(selection))
    }
}

/// `owner`'s completed `type_id` waiting in its `category` factory: the
/// factory `FactoryClass::IsComplete @ 0x004CA130` answers (its object at the
/// last stage), holding an object of that type.
///
/// The placement caller resolves the actual held type after selecting the
/// Factory. Other callers use this equality check for their typed UI query.
pub(super) fn ready_object(
    entities: &EntityStore,
    production: &ProductionState,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
) -> Option<ReadyFactoryObject> {
    if let Some(object) = production
        .factories()
        .view(owner, category)
        .and_then(|v| v.complete_object())
        && object.type_id == type_id
        && let Some(entity_id) = object.entity_id.filter(|&id| entities.contains(id))
    {
        return Some(ReadyFactoryObject {
            owner,
            holder: FactoryHolder::House(owner, category),
            entity_id,
        });
    }
    for (building_id, factory) in production
        .factories()
        .player_building_factories(owner, category)
    {
        if let Some(object) = factory.view().complete_object()
            && object.type_id == type_id
            && let Some(entity_id) = object.entity_id.filter(|&id| entities.contains(id))
        {
            return Some(ReadyFactoryObject {
                owner,
                holder: FactoryHolder::PlayerBuilding(building_id, category),
                entity_id,
            });
        }
    }
    None
}

/// Read-only identity of a completed building held by the existing House
/// factory owner. Placement shares this object-readiness authority; local
/// sidebar tab references retain their separate publication/clear history.
pub fn ready_building_entity_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let object_type =
        sim.interner
            .object_type_in_category(type_id, ObjectCategory::Building, rules)?;
    let category = production_category_for_object(object_type);
    ready_object(
        &sim.substrate.entities,
        &sim.production,
        owner,
        category,
        type_id,
    )
    .map(|object| object.entity_id())
}

/// Fixture: `owner`'s `type_id` completed in its House factory and held there
/// with its completion published, as a finished building waits for placement.
/// Returns the held object's identity.
#[cfg(any(test, feature = "test-support"))]
pub fn complete_held_building_for_test(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
) -> u64 {
    let object = sim
        .object_type(type_id, rules)
        .expect("completed-building fixture type");
    let (category, cost) = (production_category_for_object(object), object.cost.max(0));
    assert_eq!(
        sim.production
            .enqueue(owner, category, type_id, cost, i32::MAX, false, false),
        EnqueueOutcome::Started,
        "the fixture arms one fresh factory head"
    );
    let held = start_active_production(
        sim,
        rules,
        FactoryHolder::House(owner, category),
        type_id,
        &mut FrameEffects::default(),
        false,
    )
    .expect("the fixture constructs its object at StartProduction");
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(owner, category)
    );
    super::production_queue::publish_production_changes_for_tests(sim, rules, owner);
    assert!(
        sim.production
            .factories()
            .view(owner, category)
            .and_then(|factory| factory.complete_object())
            .is_some_and(|object| object.completion_accounted),
        "the Strip publishes the completed building"
    );
    held
}

/// Fixture-only bridge for tests that deliberately seed a registry kernel.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) fn construct_active_factory_fixture(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
) -> Option<u64> {
    start_active_production(
        sim,
        rules,
        FactoryHolder::House(owner, category),
        type_id,
        &mut FrameEffects::default(),
        false,
    )
}

/// HouseUpdateFactoryQueue509140, synchronously called by the represented
/// Building Unlimbo/Limbo/ReadINI/ChangeOwner sites. Reverse tail pruning
/// precedes the held-object query, synchronous Abandon/StartNext, and finally
/// empty Factory deletion (50928C..5092A0). Queries and nested destruction
/// always see the authoritative registry. No per-frame eligibility scan.
///
/// A retained head with only offline factories enters Suspend(0); a later
/// callback with an online factory resumes only a system hold (+70 && !+71).
/// Temporal start/stop has no native509140 callback; Ares adds one (hooks
/// `0x004521C8`, `0x00452218`: `building_power::ares_refresh_temporal_factories`).
/// The independent GoOnline/GoOffline owner calls here at452337/452403.
/// Test composite for [`queue_factory_update`] + `apply_call_follow_ups`
/// (production DRAINs: `CallFollowUp::FactoryQueues`, `change_owner_inherited`,
/// `techno_limbo_with_context`, `try_reveal_entity_with_context`).
#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) fn update_factory_queue(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    effects: &mut FrameEffects<'_>,
) {
    queue_factory_update(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.type_tech_levels,
        &mut sim.production,
        &sim.session,
        &sim.debug_tools,
        &mut sim.houses,
        &sim.power_states,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        owner,
        category,
    );
    sim.apply_call_follow_ups(rules, effects);
}

/// `HouseClass::Update_FactoriesQueues @ 0x00509140` for `owner`'s `category`,
/// leaving any abandon/next-start/delete work as [`CallFollowUp`] notes for
/// the caller to drain. Under Ares (`10025100`), `Building` runs `Defense`
/// first and queues `FactoryQueueSingle(Building)` behind `Defense`'s notes
/// when `Defense` left any, preserving exact recursive order.
pub(in crate::sim) fn queue_factory_update(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &mut ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
) {
    let plan = super::QueueUpdateCategories::for_update(rules.ares_form(), category);
    let before = call_follow_ups.len();
    update_single_factory_queue(
        entities,
        call_follow_ups,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        power_states,
        triggers,
        ext_modules,
        rules,
        owner,
        plan.first,
    );
    if let Some(second) = plan.deferred_second {
        if call_follow_ups.len() != before {
            call_follow_ups.push(crate::sim::world::CallFollowUp::FactoryQueueSingle {
                owner,
                category: second,
            });
            return;
        }
        update_single_factory_queue(
            entities,
            call_follow_ups,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            power_states,
            triggers,
            ext_modules,
            rules,
            owner,
            second,
        );
    }
}

/// Single-category body of `HouseClass::Update_FactoriesQueues @ 0x00509140`
/// without Ares's Building->Defense recursion.
pub(in crate::sim) fn update_single_factory_queue(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &mut ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    power_states: &PowerStates,
    triggers: &TriggerRuntime,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
) {
    let queued = production.queued_types(owner, category);
    let lost_queued_indices_desc: Vec<usize> = queued
        .into_iter()
        .enumerate()
        .rev()
        .filter_map(|(index, type_id)| {
            let lost = interner
                .object_type_in_category(type_id, category.object_category(), rules)
                .is_none_or(|object| {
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
                        object,
                        true,
                        false,
                        true,
                    )
                    .is_none()
                });
            lost.then_some(index)
        })
        .collect();
    let active_eligibility = match production.active_type(owner, category) {
        None => super::ActiveFactoryEligibility::NoActiveObject,
        Some(type_id) => {
            let object =
                interner.object_type_in_category(type_id, category.object_category(), rules);
            let has_any_factory = object.is_some_and(|object| {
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
                    object,
                    true,
                    false,
                    true,
                )
                .is_some()
            });
            if !has_any_factory {
                super::ActiveFactoryEligibility::LostAllFactories
            } else if let Some(object) = object {
                let has_online_factory = find_factory(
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
                    object,
                    true,
                    true,
                    true,
                )
                .is_some();
                if !has_online_factory {
                    super::ActiveFactoryEligibility::OfflineOnly
                } else {
                    let resume_time_to_build = if production
                        .automatic_resume_pending(owner, category)
                    {
                        production
                            .factories()
                            .view(owner, category)
                            .and_then(|factory| factory.object)
                            .map_or(0, |held| {
                                held_time_to_build(
                                    entities,
                                    interner,
                                    houses,
                                    power_states,
                                    production.live_rules(),
                                    rules,
                                    held,
                                )
                            })
                    } else {
                        0
                    };
                    let available_money = crate::sim::credit_income::available_money(houses, owner);
                    super::ActiveFactoryEligibility::Online {
                        resume_time_to_build,
                        available_money,
                    }
                }
            } else {
                super::ActiveFactoryEligibility::NoActiveObject
            }
        }
    };
    let frame = session.binary_frame();
    match production.apply_queue_update(
        owner,
        category,
        frame,
        &lost_queued_indices_desc,
        active_eligibility,
    ) {
        super::QueueUpdateDecision::NoFollowUps => {}
        super::QueueUpdateDecision::AbandonActive(abandoned) => {
            settle_abandoned(
                entities,
                call_follow_ups,
                interner,
                production,
                session,
                houses,
                rules,
                owner,
                FactoryHolder::House(owner, category),
                abandoned,
            );
            call_follow_ups
                .push(crate::sim::world::CallFollowUp::UpdateFactoryQueueTail { owner, category });
        }
        super::QueueUpdateDecision::StartNextQueued(type_id) => {
            if let Some(object) =
                interner.object_type_in_category(type_id, category.object_category(), rules)
                && let Some(selection) = super::ProductionSelection::for_type(rules, object)
            {
                call_follow_ups
                    .push(crate::sim::world::CallFollowUp::BeginProduction { owner, selection });
                call_follow_ups
                    .push(crate::sim::world::CallFollowUp::DeleteEmptyFactory { owner, category });
            } else if production
                .factories()
                .view(owner, category)
                .is_some_and(|factory| factory.object.is_none() && factory.queue.is_empty())
            {
                production.delete_factory(FactoryHolder::House(owner, category));
            }
        }
    }
}

/// The Building destructor's scalar delete of its Factory (`+0x524`,
/// `0x0043BF40..0x0043BF51`). `FactoryClass::~FactoryClass @ 0x004C9A10`
/// leaves the factory vector and, while the game is active, abandons what it
/// holds first (`0x004C9A7F..0x004C9A8A` -> `0x004C9FF0`). The delete is left
/// for the world caller after what the abandon leaves, so the settlement
/// still finds the factory it refunds from.
pub(in crate::sim) fn delete_building_factory(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    building: u64,
    game_active: bool,
) {
    if game_active {
        super::factory_ai::detach_all(call_follow_ups, production, building);
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::DeleteFactory {
        holder: FactoryHolder::Building(building),
    });
}

/// BuildingDetach44EBF0's production prelude, shared by Conceal and the
/// exact-zero damage callback. The separate Building+524 Factory is abandoned
/// first. House slots have no retained human producer binding: test the held
/// type with this building temporarily InLimbo, then ordinary HouseAbandon.
/// Source: original44EC01..44EF24; consumed factory_loss sale-queue controls.
/// Categories of House production a detaching factory building must check
/// ([`plan_building_production_detach`], [`detach_building_category_cancel`]).
#[must_use = "for each category, run detach_building_category_cancel + drain + restore limbo"]
pub(in crate::sim) struct BuildingProductionDetach {
    owner: InternedId,
    factory_rtti: i32,
    category: ProductionCategory,
}

impl BuildingProductionDetach {
    pub(in crate::sim) fn categories(&self) -> &'static [ProductionCategory] {
        // Native yards scan five literal slots53BC..53CC. BC/CC are represented
        // here. No assigning writer for the middle three was found in the bounded
        // literal-field inspection; alias writes and loaded native saves stay open.
        match self.category {
            ProductionCategory::Building => {
                &[ProductionCategory::Building, ProductionCategory::Defense]
            }
            ProductionCategory::Defense => &[ProductionCategory::Defense],
            ProductionCategory::Infantry => &[ProductionCategory::Infantry],
            ProductionCategory::Vehicle => &[ProductionCategory::Vehicle],
            ProductionCategory::Ship => &[ProductionCategory::Ship],
            ProductionCategory::Aircraft => &[ProductionCategory::Aircraft],
        }
    }
}

/// After `factory_ai::detach_all`'s notes drained, identify the detaching
/// factory building's owner, Factory RTTI and category list for
/// [`detach_building_category_cancel`].
pub(in crate::sim) fn plan_building_production_detach(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    building: u64,
) -> Option<BuildingProductionDetach> {
    let entity = entities.get(building)?;
    let object = entity_object_type(interner, entity, rules)?;
    Some(BuildingProductionDetach {
        owner: entity.owner(),
        factory_rtti: object.factory_rtti(),
        category: factory_category_for_building(object)?,
    })
}

/// Check one category of a detaching building: if that House factory holds an
/// object, temporarily raise `building`'s limbo flag, queue cancellation notes
/// via [`cancel_production_notes`] if no other factory can build it, and
/// return `Some((prior_limbo, cancelled))` so the caller drains before
/// calling `restore_factory_building_limbo`.
#[must_use = "drain follow-ups if cancelled, then call restore_factory_building_limbo"]
pub(in crate::sim) fn detach_building_category_cancel(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &mut ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    rules: &RuleSet,
    building: u64,
    plan: &BuildingProductionDetach,
    category: ProductionCategory,
) -> Option<(Option<bool>, bool)> {
    let type_id = production
        .factories()
        .view(plan.owner, category)
        .and_then(|factory| factory.object.map(|object| object.type_id))?;
    let prior = raise_factory_building_limbo(entities, building);
    let selection = interner
        .object_type_in_category(type_id, category.object_category(), rules)
        .filter(|object| {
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
                plan.owner,
                object,
                true,
                false,
                false,
            )
            .is_none()
        })
        .and_then(|object| {
            // Detach44EE9E..44EEC3 uses the held type's array index,
            // the producer's Factory RTTI, and literal Naval0/all0.
            // Keep that selector out of the broad-name Type adapter.
            Some(super::ProductionSelection {
                rtti: plan.factory_rtti,
                type_index: rules.type_array_index(object.category, &object.id)?,
                naval: false,
            })
        });
    let cancelled = selection.is_some_and(|selection| {
        cancel_production_notes(
            entities,
            call_follow_ups,
            interner,
            production,
            session,
            lifecycle_outputs,
            houses,
            rules,
            plan.owner,
            ProductionCancellation::Selected(selection),
            false,
        )
    });
    Some((prior, cancelled))
}

impl crate::sim::world::Simulation {
    /// One [`step_factories`] pass over this world's factories.
    #[cfg(any(test, feature = "test-support"))]
    pub fn step_factories_for_test(&mut self) {
        step_factories(
            &mut self.production,
            &self.session,
            &self.debug_tools,
            &self.ext_modules,
            &mut self.houses,
        );
    }
}

/// The global FactoryAI charge sweep55B66A runs after all live-object
/// callbacks and before the late House strip recheck/command tail.
///
/// VERA-only instant production follows the sweep: the trainer's Instant
/// Build for its house, then each house a Wasm module gave
/// `InstantProduction` (RFC 0001 appendix 7.5), in house array order.
pub fn step_factories(
    production: &mut ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    houses: &mut Houses,
) {
    let frame = session.binary_frame();
    let mut instant_requests = Vec::new();
    if let Some(owner) = trainer_owner(debug_tools)
        && debug_flags_for(session, debug_tools, &*houses, owner).instant_build
    {
        instant_requests.push(super::InstantBuildRequest {
            owner,
            kinds: super::factory::ALL_FACTORY_KINDS,
        });
    }
    for (index, kinds) in ext_modules.instant_production() {
        let Some(owner) = houses.order().get(index).copied() else {
            continue;
        };
        instant_requests.push(super::InstantBuildRequest { owner, kinds });
    }
    super::factory_world::step_factories_with_houses(production, houses, frame, &instant_requests);
}

/// `StripClass::Recalculate @ 0x006AA600` over the current player's builds.
/// HouseClass::Update004F8440 (4F9265..4F92E2) admits the sidebar only for
/// PlayerPtr; remote Houses still run their superweapon recheck. A type it no
/// longer keeps ([`Simulation::strip_keeps`]) sends ABANDON (event `0x10`) when it is its
/// category's active build, whose cameo holds the factory (`0x006AA7B6`),
/// and ABANDON_ALL (event `0x2E`) when the house has a factory for the
/// type's kind (`HouseClass::GetPrimaryFactory @ 0x00500510` with build
/// category 0, so a defense asks the Buildings factory; `0x006AA809..`),
/// through the existing typed native event dispatcher and
/// [`cancel_production_notes`]. Every event is decided before any runs.
///
/// Local MainTick55DC9E -> ProcessCommandQueues647260 (55DE40) executes
/// these events in the same binary-frame tail, before increment55DE7E.
/// Recheck admission is the private House+1FC owner, not a per-frame scan.
/// No RNG/timer/detach writes occur here; event execution reuses the owning
/// factory's cancellation/promotion and held-object lifecycle.
///
/// EventCtor4C6970 captures the type selector before publication: ABANDON10
/// at6AA7D5 precedes ABANDON_ALL2E at6AA8C0 for the same rejected cameo.
/// Reuse the ordinary production encoder; the shared OutList owns admission
/// and network retiming. Source: original gamemd.exe instructions.
///
/// Residual: native sidebar entry order remains separate from the retained
/// Factory build-type order used here. TAction106 requests this same House
/// recheck, as every other native +1FC writer does. Unpowered-factory cameo
/// admission remains a separate existing gap.
pub(in crate::sim) fn recalculate_strips(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> Vec<crate::sim::command::CommandEnvelope> {
    use crate::sim::command::{CommandEnvelope, ProductionEvent};
    let houses = &sim.houses;
    let production = &sim.production;
    let session = &sim.session;
    if !houses.get(&owner).is_some_and(|house| house.is_human()) {
        return Vec::new();
    }
    let mut abandons = Vec::new();
    for candidate in production.plan_strip_recheck(owner, rules.general.per_factory_queues) {
        let object = sim.interner.object_type_in_category(
            candidate.type_id,
            candidate.category.object_category(),
            rules,
        );
        if let Some(object) = object
            && !sim.strip_keeps(rules, owner, object)
            && let Some(selection) = super::ProductionSelection::for_type(rules, object)
        {
            abandons.push((
                candidate.type_id,
                selection,
                candidate.active_in_own_factory,
                candidate.has_kind_factory,
            ));
        }
    }
    let mut events = Vec::new();
    let execute_tick = session.tick().saturating_add(1);
    for (_, selection, own_factory, kind_factory) in abandons {
        for event in [
            own_factory.then_some(ProductionEvent::Abandon),
            kind_factory.then_some(ProductionEvent::AbandonAll),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(record) =
                encode_selected_production_record(session, houses, owner, event, selection)
            {
                events.push(CommandEnvelope::synchronized(record, execute_tick));
            }
        }
    }
    events
}

/// A commander has no local sidebar to publish abandon records. At the same
/// tech-tree recheck, settle its own rejected purchases on every peer. A
/// scripted head or a successor that was promoted stays with its controller.
pub(in crate::sim) fn recheck_commander_orders(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    let rejected: Vec<_> = sim
        .production
        .factories()
        .holders_insertion_ordered()
        .filter_map(|(holder, factory)| {
            let FactoryHolder::House(house, category) = holder else {
                return None;
            };
            if house != owner {
                return None;
            }
            let order = factory.object().filter(|order| order.commander_order)?;
            let product = order.entity_id?;
            let ty = sim.interner.object_type_in_category(
                order.type_id,
                category.object_category(),
                rules,
            )?;
            (!sim.strip_keeps(rules, owner, ty)).then_some((category, product))
        })
        .collect();
    for (category, product) in rejected {
        if sim
            .production
            .factories()
            .view(owner, category)
            .and_then(|factory| factory.object)
            .and_then(|order| order.entity_id)
            == Some(product)
        {
            if cancel_production_notes(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &mut sim.interner,
                &mut sim.production,
                &sim.session,
                &mut sim.lifecycle_outputs,
                &mut sim.houses,
                rules,
                owner,
                ProductionCancellation::Category(category),
                false,
            ) {
                sim.apply_call_follow_ups(rules, effects);
            }
        }
    }
}

/// `HouseClass::RecalcFactoryRates @ 0x004CA6E0`, called by the
/// reached House power assessment at508D88. The whole global Factory
/// array is walked in construction order, filtering only Owner. Held,
/// suspended and completed objects still receive SetRate; a null object
/// receives1. SetRate never restarts the already armed timer.
/// Native comparisons: engineer-repair power/rate consumer packet.
pub(in crate::sim) fn refresh_factory_rates_for_house(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses: &Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
) {
    let targets = production.rate_refresh_targets(owner);
    let rates: Vec<_> = targets
        .iter()
        .map(|target| {
            let time = target.held_object.as_ref().map_or(0, |held| {
                held_time_to_build_with_speed(
                    entities,
                    interner,
                    houses,
                    power_states,
                    production.live_rules(),
                    rules,
                    held,
                    target.single_factory_speed,
                )
            });
            (target.holder, time)
        })
        .collect();
    production.apply_rate_refresh(&rates);
}

/// A saved relationship that the live factory operations cannot publish.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("factory state for owner {owner}: {reason}")]
pub struct FactoryRestoreError {
    pub(crate) owner: InternedId,
    pub(crate) reason: &'static str,
}

/// Validate factory relationships before a loaded candidate becomes a match.
///
/// VERA-internal snapshot admission; gamemd equivalent UNCHECKED. These checks
/// follow the synchronous constructor/publication/settlement operations above,
/// not a new queue, refund or gameplay policy. Generic snapshot reference and
/// LogicVector validation precede this operation. Missing Houses and unrelated
/// limbo objects remain supported; manager pointers are not globally reciprocal.
/// VERA-only: checks each held object's InLimbo, Marked and LogicVector facts and its
/// spawn/slave links against the loaded store, their source of truth.
pub fn validate_restored_factory_state(
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
) -> Result<(), FactoryRestoreError> {
    use std::collections::BTreeSet;

    let fail = |owner, reason| FactoryRestoreError { owner, reason };
    let mut roots = BTreeSet::new();
    for (&holder, factory) in production.factories().keyed_factories() {
        let (owner, category) = (factory.owner(), factory.category());
        match holder {
            FactoryHolder::House(key_owner, key_category) => {
                if owner != key_owner || category != key_category {
                    return Err(fail(owner, "registry key disagrees with factory identity"));
                }
            }
            // `BuildingClass::Factory_AI` makes one for its building's owner,
            // holding at most one object and no queue, and counts no
            // completion. PointerExpired4CA580 may clear the held pointer
            // while retaining the Factory and all its other state.
            FactoryHolder::Building(building) => {
                let held_by_owner = entities.get(building).is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure && entity.owner() == owner
                });
                if !held_by_owner {
                    return Err(fail(
                        owner,
                        "factory's building is absent or another house's",
                    ));
                }
                if !factory.queue().is_empty() {
                    return Err(fail(owner, "building factory has a queued tail"));
                }
                if factory
                    .object()
                    .as_ref()
                    .is_some_and(|object| object.completion_accounted)
                {
                    return Err(fail(owner, "building factory accounted a completion"));
                }
            }
            FactoryHolder::PlayerBuilding(building, key_category) => {
                if category != key_category {
                    return Err(fail(owner, "registry key disagrees with factory category"));
                }
                let held_by_owner = entities.get(building).is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure && entity.owner() == owner
                });
                if !held_by_owner {
                    return Err(fail(
                        owner,
                        "player building factory is absent or another house's",
                    ));
                }
            }
        }
        if interner.try_resolve(owner).is_none() {
            return Err(fail(owner, "factory owner is absent from the interner"));
        }
        for queued in factory.queue() {
            let object = interner
                .try_resolve(queued.type_id)
                .and_then(|name| rules.object_in_category(category.object_category(), name))
                .ok_or_else(|| fail(owner, "queued type is absent from bound rules"))?;
            // HouseBegin4FA4AA/4FA573 select Unit's slot from packet Naval,
            // independently of type Naval. HouseLoad5032A5/5032C7 and
            // FactoryLoad4CA270 retain that relation. The typed lookup above
            // validates family; only Building's BuildCat further splits it.
            if object.category == ObjectCategory::Building
                && production_category_for_object(object) != category
            {
                return Err(fail(owner, "queued type disagrees with factory category"));
            }
        }
        // A queued tail without an object is live state: HouseAbandon4FAA10
        // -> StartNext4CA5A0 pops one type, and its forced Begin (4CA60A,
        // 4FA350) refuses while the only factory building sells. Factory
        // Save4CA3C0/Load4CA270 keep the tail; Update_Factory_Queue 509140
        // prunes it later.
        let Some(held) = &factory.object() else {
            continue;
        };
        let object = interner
            .try_resolve(held.type_id)
            .and_then(|name| rules.object_in_category(category.object_category(), name))
            .ok_or_else(|| fail(owner, "active type is absent from bound rules"))?;
        if object.category == ObjectCategory::Building
            && production_category_for_object(object) != category
        {
            return Err(fail(owner, "active type disagrees with factory category"));
        }
        let entity_id = held
            .entity_id
            .ok_or_else(|| fail(owner, "active object has no constructed identity"))?;
        if !roots.insert(entity_id) {
            return Err(fail(
                owner,
                "constructed identity belongs to multiple factories",
            ));
        }
        let (entity, status) = entities.get_with_status(entity_id).ok_or_else(|| {
            fail(
                owner,
                "constructed identity is absent from the entity store",
            )
        })?;
        if interner.try_resolve(entity.owner()).is_none() {
            return Err(fail(owner, "constructed identity owner is not interned"));
        }
        // Limbo ChangeOwner7014A0 reached by Action36 can transfer the
        // product without its House Factory. The two owners need not agree.
        if entity.type_ref() != held.type_id {
            return Err(fail(
                owner,
                "constructed identity disagrees with factory type",
            ));
        }
        let expected_category = EntityCategory::from(object.category);
        if entity.category() != expected_category {
            return Err(fail(
                owner,
                "constructed identity has the wrong concrete category",
            ));
        }
        if entity.seldom.spawn_owner_id.owner().is_some() || entity.seldom.slave.owner().is_some() {
            return Err(fail(owner, "factory root is itself a manager child"));
        }
        // Factory admission validates retained identity and membership, without
        // inferring health or death flags. Terminal-state admission separately
        // validates the object's lifecycle handoff.
        if !status.in_limbo()
            || status.cell_marked()
            || entity.seldom.in_logic_vector.is_member()
        {
            return Err(fail(
                owner,
                "factory object is already admitted to the world",
            ));
        }
        if held.completion_accounted && factory.progress() < super::PRODUCTION_STEPS {
            return Err(fail(
                owner,
                "completion accounting precedes completed progress",
            ));
        }
    }

    // Restrict only factory roots: native manager pointers elsewhere can alias
    // without implying reciprocal ownership, and ordinary limbo is not a root.
    for (_, factory) in production.factories().keyed_factories() {
        let owner = factory.owner();
        let Some(parent) = factory.object().and_then(|object| object.entity_id) else {
            continue;
        };
        let entity = entities.get(parent).expect("validated factory root");
        let spawn_alias = entity.spawn_manager().is_some_and(|manager| {
            manager
                .slots()
                .iter()
                .filter_map(|slot| slot.spawn())
                .any(|id| roots.contains(&id))
        });
        let slave_alias = slave_managers
            .get(parent)
            .is_some_and(|manager| manager.slaves().any(|id| roots.contains(&id)));
        if spawn_alias || slave_alias {
            return Err(fail(owner, "factory root aliases a held constructor child"));
        }
    }
    // VERA `PerFactoryQueues=yes`: each waiting order's owner and type. Its
    // scope may name a factory gone since; the next pull drops it.
    for demand in production.demands() {
        let owner = demand.owner();
        if interner.try_resolve(owner).is_none() {
            return Err(fail(
                owner,
                "waiting order's owner is absent from the interner",
            ));
        }
        interner
            .try_resolve(demand.type_id())
            .and_then(|name| rules.object_in_category(demand.category().object_category(), name))
            .ok_or_else(|| fail(owner, "waiting order's type is absent from bound rules"))?;
    }
    Ok(())
}
